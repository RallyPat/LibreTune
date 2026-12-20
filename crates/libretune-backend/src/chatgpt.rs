//! Sign in with ChatGPT for open-source desktop clients.

use crate::{Backend, BackendResult};
use axum::{extract::Query, http::StatusCode, routing::get, Router};
#[cfg(test)]
use base64::engine::general_purpose::STANDARD as B64Std;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use libretune_core::llm::providers::chatgpt::RESOURCE;
use reqwest::{Client, Url};
use ring::{digest, signature};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{net::TcpListener, sync::oneshot};
use uuid::Uuid;

const DYNAMIC_CLIENT: &str = "dynamic_agent_client";
const ISSUER: &str = "https://auth.openai.com";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const CALLBACK: &str = "/auth/callback";

/// Where OpenAI's sign-in endpoints live.
#[cfg(not(test))]
fn issuer() -> String {
    ISSUER.to_string()
}

/// The ChatGPT plan API: the `resource` the tokens are for, and the base of
/// its endpoints.
#[cfg(not(test))]
fn resource() -> String {
    RESOURCE.to_string()
}

/// Tests point the issuer and the plan API at a local stand-in, so no test
/// reaches OpenAI. Unset, they point at a closed local port.
#[cfg(test)]
static ENDPOINTS_FOR_TEST: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

#[cfg(test)]
fn endpoint_for_test(pick: impl FnOnce((String, String)) -> String) -> String {
    let _ = (ISSUER, RESOURCE);
    ENDPOINTS_FOR_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .map(pick)
        .unwrap_or_else(|| "http://127.0.0.1:9".to_string())
}

#[cfg(test)]
fn issuer() -> String {
    endpoint_for_test(|(issuer, _)| issuer)
}

#[cfg(test)]
fn resource() -> String {
    endpoint_for_test(|(_, resource)| resource)
}

#[derive(Serialize, Deserialize)]
struct Profile {
    client_id: String,
    subject: String,
    email: Option<String>,
    tokens: Option<PlanTokens>,
}

#[derive(Serialize, Deserialize)]
struct PlanTokens {
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    refresh_at: i64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    token_type: String,
    scope: String,
    expires_in: i64,
    earliest_refresh_at: Option<i64>,
}

impl TokenResponse {
    fn into_session(self) -> Result<PlanTokens, String> {
        let now = chrono::Utc::now().timestamp();
        if !self.scope.split_whitespace().any(|s| s == PLAN_SCOPE) {
            return Err("Permission to use your ChatGPT plan was not granted.".into());
        }
        if !self.token_type.eq_ignore_ascii_case("bearer")
            || self.access_token.is_empty()
            || self.refresh_token.is_empty()
            || self.expires_in <= 0
        {
            return Err("OpenAI returned an invalid ChatGPT session.".into());
        }
        Ok(PlanTokens {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at: now.saturating_add(self.expires_in),
            refresh_at: self.earliest_refresh_at.unwrap_or(now),
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Accounts {
    active: Option<String>,
    profiles: Vec<Profile>,
}

impl Accounts {
    fn active(&self) -> Option<&Profile> {
        let id = self.active.as_deref()?;
        self.profiles.iter().find(|profile| profile.client_id == id)
    }

    fn active_mut(&mut self) -> Option<&mut Profile> {
        let id = self.active.as_deref()?;
        self.profiles
            .iter_mut()
            .find(|profile| profile.client_id == id)
    }

    fn status(&self) -> ChatGptStatus {
        ChatGptStatus {
            active: self.active.clone(),
            accounts: self
                .profiles
                .iter()
                .enumerate()
                .map(|(i, profile)| AccountStatus {
                    id: profile.client_id.clone(),
                    label: format!(
                        "{} ({})",
                        profile.email.as_deref().unwrap_or("ChatGPT account"),
                        i + 1
                    ),
                    connected: profile.tokens.is_some(),
                })
                .collect(),
        }
    }
}

struct Store {
    dir: PathBuf,
}

impl Store {
    fn new(session: &Backend) -> Self {
        Self {
            dir: session.app_data_dir().join("chatgpt"),
        }
    }

    /// Keep the lock across the exchange and atomic save, including across app processes.
    fn lock(&self) -> Result<File, String> {
        fs::create_dir_all(&self.dir).map_err(storage_error)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join("session.lock"))
            .map_err(storage_error)?;
        file.try_lock().map_err(|e| format!("Could not lock the ChatGPT session. Retry after the current account operation finishes. ({e})"))?;
        Ok(file)
    }

    fn load(&self) -> Result<Accounts, String> {
        match fs::read(self.dir.join("profile.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(storage_error),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Accounts::default()),
            Err(err) => Err(storage_error(err)),
        }
    }

    fn save(&self, accounts: &Accounts) -> Result<(), String> {
        let bytes = serde_json::to_vec(accounts).map_err(storage_error)?;
        self.write("profile.json", &bytes)
    }

    fn host(&self) -> Result<String, String> {
        match fs::read_to_string(self.dir.join("host-id")) {
            Ok(id) => Ok(id),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let id = format!("urn:uuid:{}", Uuid::new_v4());
                self.write("host-id", id.as_bytes())?;
                Ok(id)
            }
            Err(err) => Err(storage_error(err)),
        }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        // NamedTempFile uses mode 0600 on Unix. On Windows the app data directory
        // inherits the user's profile ACL.
        let mut file = tempfile::NamedTempFile::new_in(&self.dir).map_err(storage_error)?;
        file.write_all(bytes).map_err(storage_error)?;
        file.as_file().sync_all().map_err(storage_error)?;
        file.persist(self.dir.join(Path::new(name)))
            .map_err(storage_error)?;
        Ok(())
    }
}

fn storage_error(error: impl std::fmt::Display) -> String {
    format!("Could not access the local ChatGPT session: {error}")
}

fn oauth_client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| "Could not initialize the ChatGPT HTTP client.".into())
}

async fn exchange(client: &Client, form: &[(&str, &str)]) -> Result<TokenResponse, String> {
    let response = client
        .post(format!("{}/api/accounts/oauth/token", issuer()))
        .form(form)
        .send()
        .await
        .map_err(|_| "Could not reach ChatGPT authorization. Try again.")?;
    let status = response.status();
    if !status.is_success() {
        let body = response.json::<Value>().await.unwrap_or_default();
        return match body["error"].as_str() {
            Some(
                "invalid_grant"
                | "invalid_refresh_token"
                | "token_expired"
                | "refresh_token_expired"
                | "refresh_token_invalidated"
                | "refresh_token_reused",
            ) => Err("ChatGPT authorization expired or was revoked. Sign in again.".into()),
            _ => Err(format!("ChatGPT authorization failed (HTTP {status}).")),
        };
    }
    response
        .json()
        .await
        .map_err(|_| "OpenAI returned an invalid authorization response.".into())
}

pub(crate) async fn access_token(session: &Backend) -> Result<String, String> {
    let store = Store::new(session);
    let _lock = store.lock()?;
    let mut accounts = store.load()?;
    let profile = accounts
        .active_mut()
        .ok_or("Sign in with ChatGPT in AI Assistant settings.")?;
    let session = profile
        .tokens
        .as_ref()
        .ok_or("Sign in with ChatGPT in AI Assistant settings.")?;
    let now = chrono::Utc::now().timestamp();
    if session.expires_at > now + 60 || (session.expires_at > now && session.refresh_at > now) {
        return Ok(session.access_token.clone());
    }
    let resource = resource();
    let next = exchange(
        &oauth_client()?,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &profile.client_id),
            ("refresh_token", &session.refresh_token),
            ("resource", resource.as_str()),
        ],
    )
    .await?
    .into_session()?;
    let token = next.access_token.clone();
    profile.tokens = Some(next);
    store.save(&accounts)?;
    Ok(token)
}

fn random_parameter() -> String {
    B64.encode(rand::random::<[u8; 32]>())
}

#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
    client_id: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Identity {
    iss: String,
    aud: Value,
    exp: i64,
    nonce: String,
    sub: String,
    email: Option<String>,
}

async fn verify_identity(
    client: &Client,
    jwt: &str,
    id: &str,
    expected_nonce: &str,
) -> Result<Identity, String> {
    const INVALID: &str = "OpenAI returned an invalid ChatGPT identity token.";
    let (signed, sig) = jwt.rsplit_once('.').ok_or(INVALID)?;
    let (header, payload) = signed.split_once('.').ok_or(INVALID)?;
    let decode = |s| B64.decode(s).map_err(|_| INVALID);
    let header: Value = serde_json::from_slice(&decode(header)?).map_err(|_| INVALID)?;
    let kid = header["kid"].as_str().ok_or(INVALID)?;
    if header["alg"] != "RS256" {
        return Err(INVALID.into());
    }
    let keys: Value = client
        .get(format!("{}/.well-known/jwks.json", issuer()))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "Could not fetch OpenAI signing keys.")?
        .json()
        .await
        .map_err(|_| "Could not read OpenAI signing keys.")?;
    let key = keys["keys"]
        .as_array()
        .and_then(|keys| {
            keys.iter()
                .find(|key| key["kid"] == kid && key["kty"] == "RSA")
        })
        .ok_or(INVALID)?;
    let n = decode(key["n"].as_str().ok_or(INVALID)?)?;
    let e = decode(key["e"].as_str().ok_or(INVALID)?)?;
    signature::RsaPublicKeyComponents { n, e }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            signed.as_bytes(),
            &decode(sig)?,
        )
        .map_err(|_| INVALID)?;
    let claims: Identity = serde_json::from_slice(&decode(payload)?).map_err(|_| INVALID)?;
    let audience_matches = claims.aud == id
        || claims
            .aud
            .as_array()
            .is_some_and(|aud| aud.len() == 1 && aud[0] == id);
    if !audience_matches
        || claims.iss != issuer()
        || claims.nonce != expected_nonce
        || claims.exp <= chrono::Utc::now().timestamp()
        || claims.sub.is_empty()
    {
        return Err(INVALID.into());
    }
    Ok(claims)
}

#[derive(Serialize)]
pub struct AccountStatus {
    pub id: String,
    pub label: String,
    pub connected: bool,
}

#[derive(Serialize)]
pub struct ChatGptStatus {
    pub active: Option<String>,
    pub accounts: Vec<AccountStatus>,
}

pub(crate) fn connected(session: &Backend) -> bool {
    Store::new(session)
        .load()
        .is_ok_and(|accounts| accounts.active().is_some_and(|p| p.tokens.is_some()))
}

#[derive(Clone, Deserialize, Serialize)]
pub struct PlanModel {
    pub slug: String,
    pub display_name: String,
    #[serde(skip_serializing)]
    visibility: String,
}

impl Backend {
    pub async fn chatgpt_status(&self) -> BackendResult<ChatGptStatus> {
        Ok(Store::new(self).load()?.status())
    }

    pub async fn chatgpt_select_account(&self, account_id: String) -> BackendResult<ChatGptStatus> {
        let store = Store::new(self);
        let _lock = store.lock()?;
        let mut accounts = store.load()?;
        if !accounts.profiles.iter().any(|p| p.client_id == account_id) {
            return Err("Unknown ChatGPT account.".into());
        }
        accounts.active = Some(account_id);
        store.save(&accounts)?;
        Ok(accounts.status())
    }

    pub async fn chatgpt_sign_in(
        &self,
        account_id: Option<String>,
    ) -> BackendResult<ChatGptStatus> {
        let store = Store::new(self);
        let _lock = store.lock()?;
        let mut accounts = store.load()?;
        let existing = account_id
            .as_ref()
            .map(|id| {
                accounts
                    .profiles
                    .iter()
                    .position(|p| &p.client_id == id)
                    .ok_or("Unknown ChatGPT account.")
            })
            .transpose()?;
        let profile = existing.map(|index| &accounts.profiles[index]);
        let saved_id = profile.map(|p| p.client_id.as_str());
        let host = store.host()?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| format!("Could not bind the sign-in callback: {e}"))?;
        let redirect = format!(
            "http://{}{}",
            listener.local_addr().map_err(storage_error)?,
            CALLBACK
        );
        let state = random_parameter();
        let nonce = random_parameter();
        let verifier = random_parameter();
        let challenge = B64.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        let resource = resource();
        let mut authorize =
            Url::parse(&format!("{}/api/accounts/authorize", issuer())).map_err(storage_error)?;
        authorize.query_pairs_mut().extend_pairs([
            ("client_id", saved_id.unwrap_or(DYNAMIC_CLIENT)),
            ("ext_agent_host_id", &host),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            (
                "scope",
                "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
            ),
            ("resource", resource.as_str()),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if let Some(email) = profile.and_then(|p| p.email.as_deref()) {
            authorize.query_pairs_mut().append_pair("login_hint", email);
        }
        if saved_id.is_none() {
            authorize
                .query_pairs_mut()
                .append_pair("agent_name_hint", "LibreTune");
        }
        let (sender, receiver) = oneshot::channel();
        let sender = std::sync::Arc::new(std::sync::Mutex::new(Some(sender)));
        let router = Router::new().route(
            CALLBACK,
            get(move |Query(callback): Query<Callback>| {
                let state = state.clone();
                let sender = sender.clone();
                async move {
                    if callback.state != state {
                        return (StatusCode::BAD_REQUEST, "Invalid ChatGPT sign-in state.");
                    }
                    if let Some(tx) = sender.lock().ok().and_then(|mut sender| sender.take()) {
                        let _ = tx.send(callback);
                    }
                    (
                        StatusCode::OK,
                        "Return to LibreTune to check your ChatGPT sign-in.",
                    )
                }
            }),
        );
        self.host
            .open_url(authorize.as_str())
            .map_err(|_| "Could not open the ChatGPT sign-in page.")?;
        // Graceful shutdown lets the browser receive its response before closing the listener.
        let (shutdown, stop) = oneshot::channel();
        let server = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = stop.await;
                })
                .await
        });
        let callback = tokio::time::timeout(Duration::from_secs(180), receiver).await;
        let _ = shutdown.send(());
        // Bound shutdown even when a loopback client is stuck.
        let mut server = server;
        if tokio::time::timeout(Duration::from_secs(1), &mut server)
            .await
            .is_err()
        {
            server.abort();
        }
        let callback = callback
            .map_err(|_| "ChatGPT sign-in timed out.")?
            .map_err(|_| "ChatGPT callback ended before sign-in.")?;
        if callback.error.is_some() {
            return Err("ChatGPT sign-in was declined or could not complete.".into());
        }
        let code = callback
            .code
            .filter(|code| !code.is_empty())
            .ok_or("Missing authorization code.")?;
        let id = match (saved_id, callback.client_id.as_deref()) {
            (Some(saved), None) => saved,
            (Some(saved), Some(returned)) if saved == returned => saved,
            (None, Some(issued)) if issued.starts_with("oaiapp_") => issued,
            _ => return Err("ChatGPT did not return the expected OAuth client ID.".into()),
        };
        let client = oauth_client()?;
        let response = exchange(
            &client,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", id),
                ("code", &code),
                ("code_verifier", &verifier),
                ("redirect_uri", &redirect),
                ("resource", resource.as_str()),
            ],
        )
        .await?;
        let identity = verify_identity(
            &client,
            response
                .id_token
                .as_deref()
                .ok_or("Missing ChatGPT identity token.")?,
            id,
            &nonce,
        )
        .await?;
        if profile.is_some_and(|p| p.subject != identity.sub) {
            return Err("Choose the previously connected ChatGPT account.".into());
        }
        let profile = Profile {
            client_id: id.into(),
            subject: identity.sub,
            email: identity.email,
            tokens: Some(response.into_session()?),
        };
        accounts.active = Some(profile.client_id.clone());
        if let Some(index) = existing {
            accounts.profiles[index] = profile;
        } else {
            if accounts
                .profiles
                .iter()
                .any(|saved| saved.client_id == profile.client_id)
            {
                return Err(
                    "This ChatGPT connection is already registered. Select it in settings.".into(),
                );
            }
            accounts.profiles.push(profile);
        }
        store.save(&accounts)?;
        Ok(accounts.status())
    }

    pub async fn chatgpt_sign_out(&self) -> BackendResult<bool> {
        let store = Store::new(self);
        let _lock = store.lock()?;
        let mut accounts = store.load()?;
        let Some(profile) = accounts.active_mut() else {
            return Ok(true);
        };
        let Some(session) = profile.tokens.take() else {
            return Ok(true);
        };
        let client = oauth_client()?;
        let form = [
            ("token", session.refresh_token.as_str()),
            ("token_type_hint", "refresh_token"),
            ("client_id", profile.client_id.as_str()),
        ];
        let mut revoked = false;
        for attempt in 0..2 {
            let result = client
                .post(format!("{}/api/accounts/oauth/revoke", issuer()))
                .form(&form)
                .send()
                .await;
            match result {
                Ok(response) if response.status() == StatusCode::OK => {
                    revoked = true;
                    break;
                }
                Ok(response) if !response.status().is_server_error() => break,
                _ if attempt == 0 => tokio::time::sleep(Duration::from_millis(300)).await,
                _ => {}
            }
        }
        store.save(&accounts)?;
        Ok(revoked)
    }

    pub async fn chatgpt_models(&self) -> BackendResult<Vec<PlanModel>> {
        #[derive(Deserialize)]
        struct Catalog {
            models: Vec<PlanModel>,
        }
        let token = access_token(self).await?;
        let result = oauth_client()?
            .get(format!("{}/models", resource()))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Could not reach the ChatGPT model catalog.")?;
        if !result.status().is_success() {
            return Err(format!(
                "ChatGPT could not list models (HTTP {}). Check your connection and plan permissions.",
                result.status()
            ).into());
        }
        let catalog: Catalog = result
            .json()
            .await
            .map_err(|_| "OpenAI returned an invalid ChatGPT model catalog.")?;
        Ok(catalog
            .models
            .into_iter()
            .filter(|model| model.visibility == "list")
            .collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn identity_only_grant_cannot_be_used_for_plan_requests() {
        let response = TokenResponse {
            access_token: "access".into(),
            refresh_token: "refresh".into(),
            id_token: None,
            token_type: "Bearer".into(),
            scope: "openid profile resource.invoke".into(),
            expires_in: 3600,
            earliest_refresh_at: None,
        };
        assert!(response.into_session().is_err());
    }

    #[test]
    fn store_keeps_host_id_and_locks_session_operations() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store {
            dir: dir.path().into(),
        };
        let lock = store.lock().unwrap();
        assert!(store.lock().is_err());
        let host = store.host().unwrap();
        store.save(&Accounts::default()).unwrap();
        assert_eq!(store.host().unwrap(), host);
        assert!(store.load().unwrap().profiles.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join("profile.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(lock);
        assert!(store.lock().is_ok());
    }

    use crate::test_fixtures::INI_SYMBOLS;
    use crate::testing::RecordingHost;
    use axum::{extract::Form, http::HeaderMap, routing::post, Json};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Saves a signed-in account straight to the store, as a finished
    /// sign-in would, with tokens valid until `expires_at`.
    pub(crate) fn sign_in_offline(session: &Backend, expires_at: i64) {
        let store = Store::new(session);
        fs::create_dir_all(&store.dir).unwrap();
        store
            .save(&Accounts {
                active: Some("oaiapp_offline".into()),
                profiles: vec![Profile {
                    client_id: "oaiapp_offline".into(),
                    subject: "user-offline".into(),
                    email: None,
                    tokens: Some(PlanTokens {
                        access_token: "access-offline".into(),
                        refresh_token: "refresh-offline".into(),
                        expires_at,
                        refresh_at: expires_at,
                    }),
                }],
            })
            .unwrap();
    }

    /// An RSA key made for these tests only (`openssl genpkey`, PKCS#8 DER):
    /// it signs the stand-in issuer's identity tokens and nothing else.
    const TEST_SIGNING_KEY: &str = concat!(
        "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQC/GTFLH424WBKqCtkcUwOhuocX",
        "E+sla5t4N5YpSX1fm8KZ2HP+2wTRfIUOBditckBr82xhYh2inJLOVa/OSVHP5rDmvFcQupPYSv2j",
        "Mw6oysxCrgeIOX0mXNt76vca+Cj4rFojrLopR3tcvjq8lBFOtdJTOoDBNP+ZRFUfo9C8CZEVjuxp",
        "APmOpgL13PRBq7hOLU/w5D/DjZw8fPid0sZWcaHGVzFfUgewdjQ5XKkYNMySBnvjS8VVEXd3KWpT",
        "FK7U+Kg0Riu/DbdVsbLpGbO/9o3CzInqNUCON4a6t+VceTvng0wkz86f5JQyuuxNw5CNSS3nU+US",
        "WjppmyJO8urPAgMBAAECggEAHXTOqlvExqOczOU7LiiFqMpNxHrnhi8eGdvHo7mWP8SMrJY22xP7",
        "nCbrg4vXKHUyBPHSxPgQxV4JKxD+NngKylcu8YIakZOQ8ogsrJlUKySHc8fLlW33IpCxrFo9mMSj",
        "3CEFC/a2A2LnWxZfi23vdQiF0Rp1elKnC4MC9AuWQ0WaDSeGd7J8aK3vhy0fhYuZkGc/7iNkpWR8",
        "wCcOv3qZzA/j7NCJjAeffgeM3cYJI6KYejB0yYEvPEv7QZ8KXSAIc+A4k7xdl6LoTABjfVeUqjkF",
        "xXgvg27QIDtwEPjPoRE5Cs2tb6Jk9JjXAluE4t18S7PzxyoLWlBAnzTQ7xl/MQKBgQDemPDjlFBv",
        "K2wDEKqdsA/ctFvWP/dYBXI89oL3VX1AJsHCFmfrN3N0kydggiPNL4S4X5DuBqawGPZbuv2DwrpU",
        "Qziw1MiXFOfILgvusAZ8sytwzF+TuBslw5jJSNpWUnE+7dWcLmxkWzGoIvMqltvTbAgeMkvu3vOp",
        "9D5uNg/9IwKBgQDbxjhFxYLfWoAWxp5GfD4q3nkgWjlQvOmZCSlr5/OSfEbo1898ky+69cymeQ/V",
        "VBeFJlKB5tU2i/OWPvoUYIx9cQrQTCgLdzL2IEf3EJpV+LsY8jhT6xY2lwkqtP+NRLNYQTmECab1",
        "7PjF9+UsCalEk1XaxAmr/eOtT5EbMEqEZQKBgQCNEwMASNwdSLjAzIxFOfMjnk7h31JkP7dh+Z2R",
        "IWYrBSUhW8/qnA8ZH7YCDRihju8fZrnUkPSNgJSKGF1ZZ01t39iLAaBLWB15me1IDdleqLLsXypn",
        "1XOnIGqxjvGJaeCJ0HPj8uwRQlabR+My579UJBCVCq1jK3vkB36VnL/PXwKBgB50t7OjjWFab0m4",
        "uJJYAV17exmqpyqzI0Qb6uuTN0PjiQgXcB95XjHwgi3HtRQBFUlUaDasQHvQpS77BzjvsEhp8++t",
        "vhboq91D1/U7DchAMd1hI8EtYOSrxY9vicKP9LKUR14u4D5QWqFEmzOhGx3vtQQeCqEVDAombptv",
        "88OpAoGBAMk0WD6Bh/+WHQ0wpmUyzT79aMMGnCBI0UPuvXwfF8453fJ/wnlJEkRPsSVn3rEogySa",
        "HwySrR9hU08p/jyy8aRfW/DPsZnvjtXT7kZHiuefxwSOVe9bxaTPA2DNK5ygZRFFpm8UN+nmN1Hr",
        "SSen2CS9CUTakLRpfjqdn+AkdhMa",
    );

    /// How the stand-in OpenAI behaves, and what it was sent.
    struct Fake {
        /// The issuer's URL, which goes into identity tokens.
        issuer: String,
        subject: String,
        /// The `nonce` the authorize page was opened with.
        nonce: String,
        /// Put a different nonce in the identity token.
        wrong_nonce: bool,
        scope: String,
        /// The token endpoint answers with this status (and `error` body).
        token_error: Option<(u16, &'static str)>,
        revoke_status: u16,
        models_status: u16,
        tokens_issued: usize,
        /// Every form posted to the token and revoke endpoints.
        forms: Vec<(String, HashMap<String, String>)>,
        /// The authorize URLs the browser was sent to.
        authorize_urls: Vec<Url>,
        /// What the browser sends back to the callback, as query pairs;
        /// `{state}` stands for the authorize request's state.
        callbacks: Vec<Vec<(&'static str, String)>>,
        models_auth: Vec<String>,
    }

    struct FakeOpenAi {
        fake: Arc<Mutex<Fake>>,
    }

    impl Drop for FakeOpenAi {
        fn drop(&mut self) {
            *ENDPOINTS_FOR_TEST.lock().unwrap() = None;
        }
    }

    impl FakeOpenAi {
        /// Starts the stand-in and points the issuer and plan API at it.
        /// Hold [`INI_SYMBOLS`] while it lives: the endpoints are process-wide.
        async fn start() -> Self {
            let der = B64Std.decode(TEST_SIGNING_KEY).unwrap();
            let key = Arc::new(signature::RsaKeyPair::from_pkcs8(&der).unwrap());
            let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let fake = Arc::new(Mutex::new(Fake {
                issuer: url.clone(),
                subject: "user-1".into(),
                nonce: String::new(),
                wrong_nonce: false,
                scope: format!("openid offline_access {PLAN_SCOPE}"),
                token_error: None,
                revoke_status: 200,
                models_status: 200,
                tokens_issued: 0,
                forms: Vec::new(),
                authorize_urls: Vec::new(),
                callbacks: vec![vec![
                    ("code", "code-1".into()),
                    ("state", "{state}".into()),
                    ("client_id", "oaiapp_test".into()),
                ]],
                models_auth: Vec::new(),
            }));

            let jwks = {
                let public = signature::RsaPublicKeyComponents::<Vec<u8>>::from(key.public());
                serde_json::json!({ "keys": [
                    { "kid": "other", "kty": "EC" },
                    { "kid": "test-key", "kty": "RSA", "n": B64.encode(&public.n), "e": B64.encode(&public.e) },
                ]})
            };
            let token = {
                let (fake, key) = (Arc::clone(&fake), Arc::clone(&key));
                move |Form(form): Form<HashMap<String, String>>| {
                    let (fake, key) = (Arc::clone(&fake), Arc::clone(&key));
                    async move { token_response(&fake, &key, form) }
                }
            };
            let revoke = {
                let fake = Arc::clone(&fake);
                move |Form(form): Form<HashMap<String, String>>| {
                    let fake = Arc::clone(&fake);
                    async move {
                        let mut f = fake.lock().unwrap();
                        f.forms.push(("revoke".into(), form));
                        StatusCode::from_u16(f.revoke_status).unwrap()
                    }
                }
            };
            let models = {
                let fake = Arc::clone(&fake);
                move |headers: HeaderMap| {
                    let fake = Arc::clone(&fake);
                    async move {
                        let mut f = fake.lock().unwrap();
                        let auth = headers["authorization"].to_str().unwrap().to_string();
                        f.models_auth.push(auth);
                        (
                            StatusCode::from_u16(f.models_status).unwrap(),
                            Json(serde_json::json!({ "models": [
                                { "slug": "gpt-a", "display_name": "GPT A", "visibility": "list" },
                                { "slug": "gpt-hidden", "display_name": "Hidden", "visibility": "hide" },
                            ]})),
                        )
                    }
                }
            };
            let router = Router::new()
                .route(
                    "/.well-known/jwks.json",
                    get(move || async move { Json(jwks) }),
                )
                .route("/api/accounts/oauth/token", post(token))
                .route("/api/accounts/oauth/revoke", post(revoke))
                .route("/plan/models", get(models));
            tokio::spawn(async move { axum::serve(listener, router).await });
            *ENDPOINTS_FOR_TEST.lock().unwrap() = Some((url.clone(), format!("{url}/plan")));
            Self { fake }
        }

        fn with<R>(&self, f: impl FnOnce(&mut Fake) -> R) -> R {
            f(&mut self.fake.lock().unwrap())
        }

        /// A session whose browser goes to the authorize page and comes back
        /// to the callback the way [`Fake::callbacks`] says.
        fn session(&self) -> (Backend, Arc<RecordingHost>) {
            let host = RecordingHost::new();
            let fake = Arc::clone(&self.fake);
            host.set_browser(Box::new(move |url| {
                let url = Url::parse(url).unwrap();
                let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
                let callbacks = {
                    let mut f = fake.lock().unwrap();
                    f.nonce = query["nonce"].clone();
                    f.authorize_urls.push(url.clone());
                    f.callbacks.clone()
                };
                let redirect = query["redirect_uri"].clone();
                let state = query["state"].clone();
                tokio::spawn(async move {
                    for pairs in callbacks {
                        let mut back = Url::parse(&redirect).unwrap();
                        for (name, value) in pairs {
                            back.query_pairs_mut()
                                .append_pair(name, &value.replace("{state}", &state));
                        }
                        let _ = reqwest::get(back).await;
                    }
                });
                Ok(())
            }));
            (Backend::new(host.clone()), host)
        }
    }

    fn sign_jwt(key: &signature::RsaKeyPair, claims: &Value) -> String {
        let header = serde_json::json!({ "alg": "RS256", "kid": "test-key", "typ": "JWT" });
        let signed = format!(
            "{}.{}",
            B64.encode(header.to_string()),
            B64.encode(claims.to_string())
        );
        let mut sig = vec![0; key.public().modulus_len()];
        key.sign(
            &signature::RSA_PKCS1_SHA256,
            &ring::rand::SystemRandom::new(),
            signed.as_bytes(),
            &mut sig,
        )
        .unwrap();
        format!("{signed}.{}", B64.encode(sig))
    }

    fn token_response(
        fake: &Arc<Mutex<Fake>>,
        key: &signature::RsaKeyPair,
        form: HashMap<String, String>,
    ) -> (StatusCode, Json<Value>) {
        let mut f = fake.lock().unwrap();
        f.forms.push(("token".into(), form.clone()));
        if let Some((status, error)) = f.token_error {
            return (
                StatusCode::from_u16(status).unwrap(),
                Json(serde_json::json!({ "error": error })),
            );
        }
        f.tokens_issued += 1;
        let n = f.tokens_issued;
        let mut body = serde_json::json!({
            "access_token": format!("access-{n}"),
            "refresh_token": format!("refresh-{n}"),
            "token_type": "Bearer",
            "scope": f.scope,
            "expires_in": 3600,
        });
        if form["grant_type"] == "authorization_code" {
            let claims = serde_json::json!({
                "iss": f.issuer,
                "aud": form["client_id"],
                "exp": chrono::Utc::now().timestamp() + 600,
                "nonce": if f.wrong_nonce { "not-the-nonce".to_string() } else { f.nonce.clone() },
                "sub": f.subject,
                "email": "driver@example.com",
            });
            body["id_token"] = Value::String(sign_jwt(key, &claims));
        }
        (StatusCode::OK, Json(body))
    }

    fn expire_tokens(session: &Backend) {
        let store = Store::new(session);
        let mut accounts = store.load().unwrap();
        let tokens = accounts.active_mut().unwrap().tokens.as_mut().unwrap();
        tokens.expires_at = chrono::Utc::now().timestamp() - 1;
        store.save(&accounts).unwrap();
    }

    fn err<T>(result: BackendResult<T>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        }
    }

    #[tokio::test]
    async fn with_no_account_there_is_nothing_to_select_or_use() {
        let session = Backend::for_test();
        let status = session.chatgpt_status().await.unwrap();
        assert_eq!(status.active, None);
        assert!(status.accounts.is_empty());
        assert!(!connected(&session));
        assert_eq!(
            err(session.chatgpt_select_account("oaiapp_x".into()).await),
            "Unknown ChatGPT account."
        );
        assert_eq!(
            access_token(&session).await.unwrap_err(),
            "Sign in with ChatGPT in AI Assistant settings."
        );
        assert_eq!(
            err(session.chatgpt_sign_in(Some("oaiapp_x".into())).await),
            "Unknown ChatGPT account."
        );
        // Signing out with nobody signed in is done already.
        assert!(session.chatgpt_sign_out().await.unwrap());
    }

    #[tokio::test]
    async fn signing_in_saves_the_account_and_its_plan_tokens() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        let (session, _host) = openai.session();

        let status = session.chatgpt_sign_in(None).await.unwrap();
        assert_eq!(status.active.as_deref(), Some("oaiapp_test"));
        assert_eq!(status.accounts.len(), 1);
        assert_eq!(status.accounts[0].label, "driver@example.com (1)");
        assert!(status.accounts[0].connected);
        assert!(connected(&session));

        let (authorize, form) =
            openai.with(|f| (f.authorize_urls[0].clone(), f.forms[0].1.clone()));
        let query: HashMap<String, String> = authorize.query_pairs().into_owned().collect();
        assert_eq!(authorize.path(), "/api/accounts/authorize");
        assert_eq!(query["client_id"], DYNAMIC_CLIENT);
        assert_eq!(query["agent_name_hint"], "LibreTune");
        assert!(!query.contains_key("login_hint"));
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["code_challenge_method"], "S256");
        assert!(query["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert!(query["redirect_uri"].ends_with(CALLBACK));
        let host_id = fs::read_to_string(session.app_data_dir().join("chatgpt/host-id")).unwrap();
        assert_eq!(query["ext_agent_host_id"], host_id);
        // The code is exchanged with the verifier the challenge was made from.
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["client_id"], "oaiapp_test");
        assert_eq!(form["code"], "code-1");
        assert_eq!(form["redirect_uri"], query["redirect_uri"]);
        assert_eq!(
            B64.encode(digest::digest(
                &digest::SHA256,
                form["code_verifier"].as_bytes()
            )),
            query["code_challenge"]
        );
        assert_eq!(access_token(&session).await.unwrap(), "access-1");

        // The plan's models, as the account sees them.
        let models = session.chatgpt_models().await.unwrap();
        assert_eq!(
            models.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
            ["gpt-a"]
        );
        assert_eq!(openai.with(|f| f.models_auth.clone()), ["Bearer access-1"]);

        // Expired tokens are refreshed, and the new ones kept.
        expire_tokens(&session);
        session.chatgpt_models().await.unwrap();
        let refresh = openai.with(|f| f.forms.last().unwrap().1.clone());
        assert_eq!(refresh["grant_type"], "refresh_token");
        assert_eq!(refresh["refresh_token"], "refresh-1");
        assert_eq!(openai.with(|f| f.models_auth[1].clone()), "Bearer access-2");
        assert_eq!(access_token(&session).await.unwrap(), "access-2");

        // Signing in again to the same account asks for it by name.
        openai.with(|f| {
            f.callbacks = vec![vec![("code", "code-2".into()), ("state", "{state}".into())]]
        });
        let status = session
            .chatgpt_sign_in(Some("oaiapp_test".into()))
            .await
            .unwrap();
        assert_eq!(status.accounts.len(), 1);
        let again: HashMap<String, String> =
            openai.with(|f| f.authorize_urls[1].query_pairs().into_owned().collect());
        assert_eq!(again["client_id"], "oaiapp_test");
        assert_eq!(again["login_hint"], "driver@example.com");
        assert!(!again.contains_key("agent_name_hint"));
        assert_eq!(access_token(&session).await.unwrap(), "access-3");

        let status = session
            .chatgpt_select_account("oaiapp_test".into())
            .await
            .unwrap();
        assert_eq!(status.active.as_deref(), Some("oaiapp_test"));

        // Signing out revokes the refresh token and forgets the tokens, not
        // the account.
        assert!(session.chatgpt_sign_out().await.unwrap());
        let revoke = openai.with(|f| f.forms.last().unwrap().clone());
        assert_eq!(revoke.0, "revoke");
        assert_eq!(revoke.1["token"], "refresh-3");
        assert_eq!(revoke.1["token_type_hint"], "refresh_token");
        let status = session.chatgpt_status().await.unwrap();
        assert!(!status.accounts[0].connected);
        assert!(!connected(&session));
        assert!(session.chatgpt_sign_out().await.unwrap());
    }

    #[tokio::test]
    async fn a_bad_callback_is_turned_away_and_the_good_one_waited_for() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        openai.with(|f| {
            f.callbacks.insert(
                0,
                vec![("code", "stolen".into()), ("state", "forged".into())],
            );
        });
        let (session, _host) = openai.session();
        session.chatgpt_sign_in(None).await.unwrap();
        assert_eq!(openai.with(|f| f.forms[0].1["code"].clone()), "code-1");
    }

    #[tokio::test]
    async fn a_sign_in_that_goes_wrong_saves_nothing() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        type Case = (&'static str, Box<dyn Fn(&mut Fake)>);
        let cases: Vec<Case> = vec![
            (
                "ChatGPT sign-in was declined or could not complete.",
                Box::new(|f| {
                    f.callbacks = vec![vec![
                        ("state", "{state}".into()),
                        ("error", "access_denied".into()),
                    ]]
                }),
            ),
            (
                "Missing authorization code.",
                Box::new(|f| {
                    f.callbacks = vec![vec![
                        ("state", "{state}".into()),
                        ("client_id", "oaiapp_test".into()),
                    ]]
                }),
            ),
            (
                "ChatGPT did not return the expected OAuth client ID.",
                Box::new(|f| {
                    f.callbacks = vec![vec![
                        ("code", "c".into()),
                        ("state", "{state}".into()),
                        ("client_id", "someone_else".into()),
                    ]]
                }),
            ),
            (
                "OpenAI returned an invalid ChatGPT identity token.",
                Box::new(|f| f.wrong_nonce = true),
            ),
            (
                "Permission to use your ChatGPT plan was not granted.",
                Box::new(|f| f.scope = "openid offline_access".into()),
            ),
            (
                "ChatGPT authorization failed (HTTP 500 Internal Server Error).",
                Box::new(|f| f.token_error = Some((500, "server_error"))),
            ),
            (
                "ChatGPT authorization expired or was revoked. Sign in again.",
                Box::new(|f| f.token_error = Some((400, "invalid_grant"))),
            ),
        ];
        for (message, setup) in cases {
            openai.with(|f| {
                f.callbacks = vec![vec![
                    ("code", "code-1".into()),
                    ("state", "{state}".into()),
                    ("client_id", "oaiapp_test".into()),
                ]];
                f.wrong_nonce = false;
                f.scope = format!("openid offline_access {PLAN_SCOPE}");
                f.token_error = None;
                setup(f);
            });
            let (session, _host) = openai.session();
            assert_eq!(err(session.chatgpt_sign_in(None).await), message);
            assert!(
                session.chatgpt_status().await.unwrap().accounts.is_empty(),
                "{message}"
            );
        }
    }

    #[tokio::test]
    async fn an_account_cannot_be_registered_twice_or_swapped_for_another() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        let (session, _host) = openai.session();
        session.chatgpt_sign_in(None).await.unwrap();

        // A new sign-in that comes back as the same client.
        assert_eq!(
            err(session.chatgpt_sign_in(None).await),
            "This ChatGPT connection is already registered. Select it in settings."
        );
        // Signing in again to an account as somebody else.
        openai.with(|f| f.subject = "user-2".into());
        assert_eq!(
            err(session.chatgpt_sign_in(Some("oaiapp_test".into())).await),
            "Choose the previously connected ChatGPT account."
        );
        assert_eq!(session.chatgpt_status().await.unwrap().accounts.len(), 1);
    }

    #[tokio::test]
    async fn without_a_browser_there_is_no_sign_in() {
        let _lock = INI_SYMBOLS.lock().await;
        let _openai = FakeOpenAi::start().await;
        let session = Backend::for_test();
        assert_eq!(
            err(session.chatgpt_sign_in(None).await),
            "Could not open the ChatGPT sign-in page."
        );
    }

    #[tokio::test]
    async fn a_revoked_refresh_or_a_refused_catalog_is_reported() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        let (session, _host) = openai.session();
        session.chatgpt_sign_in(None).await.unwrap();

        openai.with(|f| f.models_status = 403);
        assert_eq!(
            err(session.chatgpt_models().await),
            "ChatGPT could not list models (HTTP 403 Forbidden). Check your connection and plan permissions."
        );

        expire_tokens(&session);
        openai.with(|f| f.token_error = Some((400, "refresh_token_reused")));
        assert_eq!(
            access_token(&session).await.unwrap_err(),
            "ChatGPT authorization expired or was revoked. Sign in again."
        );
    }

    #[tokio::test]
    async fn signing_out_reports_whether_the_token_was_revoked() {
        let _lock = INI_SYMBOLS.lock().await;
        let openai = FakeOpenAi::start().await;
        for (status, revoked, attempts) in [(400, false, 1), (503, false, 2)] {
            openai.with(|f| {
                f.revoke_status = status;
                f.forms.clear();
            });
            let (session, _host) = openai.session();
            session.chatgpt_sign_in(None).await.unwrap();
            assert_eq!(session.chatgpt_sign_out().await.unwrap(), revoked);
            let tries = openai.with(|f| f.forms.iter().filter(|(k, _)| k == "revoke").count());
            assert_eq!(tries, attempts, "HTTP {status}");
            // The tokens are forgotten either way.
            assert!(!connected(&session));
        }
    }

    #[test]
    fn a_grant_without_an_access_token_is_refused() {
        let bad_session = TokenResponse {
            access_token: String::new(),
            refresh_token: "r".into(),
            id_token: None,
            token_type: "Bearer".into(),
            scope: PLAN_SCOPE.into(),
            expires_in: 3600,
            earliest_refresh_at: None,
        };
        assert_eq!(
            bad_session.into_session().err().as_deref(),
            Some("OpenAI returned an invalid ChatGPT session.")
        );
    }
}
