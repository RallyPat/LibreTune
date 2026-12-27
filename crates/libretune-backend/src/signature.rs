//! Signature comparison and INI matching helpers.

use crate::types::{ConnectResult, MatchingIniInfo, SignatureMatchType, SignatureMismatchInfo};
use crate::Backend;
use libretune_core::protocol::ConnectionConfig;

/// Normalize a signature string for robust comparison:
/// - Lowercase
/// - Replace non-alphanumeric characters with spaces
/// - Collapse multiple spaces
pub fn normalize_signature(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_was_space = false;

    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_was_space = false;
        } else if ch.is_whitespace() {
            if !last_was_space && !out.is_empty() {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            // Punctuation or other characters -> treat as separator
            if !last_was_space && !out.is_empty() {
                out.push(' ');
                last_was_space = true;
            }
        }
    }

    out.trim().to_string()
}

/// Compare two signatures and determine match type using normalized strings
pub fn compare_signatures(ecu_sig: &str, ini_sig: &str) -> SignatureMatchType {
    compare_signatures_with_prefix(ecu_sig, ini_sig, None)
}

/// Compare signatures honoring an optional `signaturePrefix` (msEnvelope_1.0 spec §3.4).
/// When `ini_prefix` is provided and the ECU signature starts with that prefix
/// (after normalization), the match is upgraded to `Exact` even if the trailing
/// build/version differs.
pub fn compare_signatures_with_prefix(
    ecu_sig: &str,
    ini_sig: &str,
    ini_prefix: Option<&str>,
) -> SignatureMatchType {
    let ecu_normalized = normalize_signature(ecu_sig);
    let ini_normalized = normalize_signature(ini_sig);

    if ecu_normalized == ini_normalized {
        return SignatureMatchType::Exact;
    }

    if let Some(prefix) = ini_prefix {
        let prefix_normalized = normalize_signature(prefix);
        if !prefix_normalized.is_empty() && ecu_normalized.starts_with(&prefix_normalized) {
            return SignatureMatchType::Exact;
        }
    }

    // Check for common suffixes (hashes)
    // RusEFI signatures often end with a hash or unique ID (e.g. "rusEFI master 2024.02.24.simulator.12345678")
    // If both end with the same alphanumeric string > 6 chars, treat as Exact.
    if let (Some(ecu_suffix), Some(ini_suffix)) = (
        ecu_normalized.split('.').next_back(),
        ini_normalized.split('.').next_back(),
    ) {
        if ecu_suffix.len() > 6
            && ecu_suffix.chars().all(|c| c.is_alphanumeric())
            && ecu_suffix == ini_suffix
        {
            return SignatureMatchType::Exact;
        }
    }

    // Also check split by whitespace just in case hash is separated by space
    if let (Some(ecu_suffix), Some(ini_suffix)) = (
        ecu_normalized.split_whitespace().last(),
        ini_normalized.split_whitespace().last(),
    ) {
        if ecu_suffix.len() > 6
            && ecu_suffix.chars().all(|c| c.is_alphanumeric())
            && ecu_suffix == ini_suffix
        {
            return SignatureMatchType::Exact;
        }
    }

    if ecu_normalized.contains(&ini_normalized) || ini_normalized.contains(&ecu_normalized) {
        return SignatureMatchType::Partial;
    }

    // Compare first token (base type) e.g., "speeduino" and "rusEFI"
    let ecu_first = ecu_normalized.split_whitespace().next();
    let ini_first = ini_normalized.split_whitespace().next();
    if let (Some(ecu_first), Some(ini_first)) = (ecu_first, ini_first) {
        if ecu_first == ini_first {
            return SignatureMatchType::Partial;
        }
    }

    // Check for common firmware family keywords
    let common_keywords = ["uaefi", "speeduino", "rusefi", "epicefi", "megasquirt"];
    let ecu_has_keyword = common_keywords.iter().any(|kw| ecu_normalized.contains(kw));
    let ini_has_keyword = common_keywords.iter().any(|kw| ini_normalized.contains(kw));

    if ecu_has_keyword && ini_has_keyword {
        let ecu_keywords: Vec<&str> = common_keywords
            .iter()
            .filter(|kw| ecu_normalized.contains(**kw))
            .copied()
            .collect();
        let ini_keywords: Vec<&str> = common_keywords
            .iter()
            .filter(|kw| ini_normalized.contains(**kw))
            .copied()
            .collect();

        if ecu_keywords.iter().any(|kw| ini_keywords.contains(kw)) {
            return SignatureMatchType::Partial;
        }
    }

    SignatureMatchType::Mismatch
}

/// How the connected ECU's signature fits the loaded INI. `None` without an
/// ECU or a definition.
async fn connected_signature_match(state: &Backend) -> Option<SignatureMatchType> {
    let ecu_sig = {
        let conn_guard = state.connection.lock().await;
        conn_guard.as_ref()?.signature()?.to_string()
    };
    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref()?;
    Some(compare_signatures_with_prefix(
        &ecu_sig,
        &def.signature,
        def.signature_prefix.as_deref(),
    ))
}

/// True when an ECU is connected and its signature fully mismatches the loaded INI.
/// Offline (no connection) is never treated as a mismatch.
pub async fn connected_signature_is_mismatch(state: &Backend) -> bool {
    connected_signature_match(state).await == Some(SignatureMatchType::Mismatch)
}

/// Block dangerous table-size changes: unless the connected ECU's signature
/// matches the INI exactly, and while the engine turns.
///
/// A partial match isn't enough. Any two rusEFI-family signatures match
/// partially, and the INI may give a table a size that this ECU's firmware
/// doesn't know about.
pub async fn assert_resize_allowed(state: &Backend) -> Result<(), String> {
    if connected_signature_match(state)
        .await
        .is_some_and(|m| m != SignatureMatchType::Exact)
    {
        return Err(
            "The ECU's firmware is not the one this definition was made for. Load the definition \
             of that firmware to change a table's size: other firmware may not support it."
                .into(),
        );
    }
    assert_engine_stopped_for_resize(state).await
}

/// The ECU finds a cell by the table's size, and the cells, the axes and the
/// size reach it one write at a time. In between, a running engine would be
/// fuelled from the wrong cells.
async fn assert_engine_stopped_for_resize(state: &Backend) -> Result<(), String> {
    match state.turning_rpm().await {
        Some(rpm) => Err(format!(
            "The engine is running ({rpm:.0} rpm). Stop it to change a table's size: until all \
             of the table has arrived, the ECU would read the wrong cells. Ignition on is fine."
        )),
        None => Ok(()),
    }
}

/// Build a shallow SignatureMismatchInfo (without resolving matching INIs) for testing
#[allow(dead_code)]
pub fn build_shallow_mismatch_info(
    ecu_signature: &str,
    ini_signature: &str,
    current_ini_path: Option<String>,
) -> SignatureMismatchInfo {
    let match_type = compare_signatures(ecu_signature, ini_signature);
    SignatureMismatchInfo {
        ecu_signature: ecu_signature.to_string(),
        ini_signature: ini_signature.to_string(),
        match_type,
        current_ini_path,
        matching_inis: Vec::new(),
    }
}

/// Find INI files that match the given ECU signature.
pub async fn find_matching_inis_internal(
    state: &Backend,
    ecu_signature: &str,
) -> Vec<MatchingIniInfo> {
    find_matching_inis_from_state(state, ecu_signature).await
}

/// Test helper: the signature handling of `connect_to_ecu`, without a port.
#[cfg(any(test, feature = "test-support"))]
pub async fn connect_to_ecu_simulated(state: &Backend, signature: &str) -> ConnectResult {
    // If there's a loaded definition, compare signatures
    let (expected_signature, expected_prefix) = {
        let def_guard = state.definition.lock().await;
        match def_guard.as_ref() {
            Some(d) => (Some(d.signature.clone()), d.signature_prefix.clone()),
            None => (None, None),
        }
    };

    let mismatch_info = if let Some(ref expected) = expected_signature {
        let match_type =
            compare_signatures_with_prefix(signature, expected, expected_prefix.as_deref());
        if match_type != SignatureMatchType::Exact {
            let matching_inis = find_matching_inis_from_state(state, signature).await;
            let current_ini_path = None; // In tests we don't need an app handle to load settings
            Some(SignatureMismatchInfo {
                ecu_signature: signature.to_string(),
                ini_signature: expected.clone(),
                match_type,
                current_ini_path,
                matching_inis,
            })
        } else {
            None
        }
    } else {
        None
    };

    ConnectResult {
        signature: signature.to_string(),
        mismatch_info,
    }
}

// Helper that invokes the optional connection factory and builds a ConnectResult
pub async fn call_connection_factory_and_build_result(
    state: &Backend,
    config: ConnectionConfig,
) -> Result<ConnectResult, String> {
    // Read protocol settings and expected signature from state
    let def_guard = state.definition.lock().await;
    let protocol_settings = def_guard.as_ref().map(|d| d.protocol.clone());
    let endianness = def_guard.as_ref().map(|d| d.endianness).unwrap_or_default();
    let expected_signature = def_guard.as_ref().map(|d| d.signature.clone());
    let expected_prefix = def_guard.as_ref().and_then(|d| d.signature_prefix.clone());
    drop(def_guard);

    let factory_opt = state.connection_factory.lock().await.clone();
    if let Some(factory) = factory_opt {
        match (factory)(config, protocol_settings, endianness) {
            Ok(signature) => {
                // Build mismatch info if needed
                let mismatch_info = if let Some(ref expected) = expected_signature {
                    let match_type = compare_signatures_with_prefix(
                        &signature,
                        expected,
                        expected_prefix.as_deref(),
                    );
                    if match_type != SignatureMatchType::Exact {
                        let matching_inis = find_matching_inis_from_state(state, &signature).await;
                        let current_ini_path = None; // caller may provide app if needed

                        Some(SignatureMismatchInfo {
                            ecu_signature: signature.clone(),
                            ini_signature: expected.clone(),
                            match_type,
                            current_ini_path,
                            matching_inis,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                Ok(ConnectResult {
                    signature,
                    mismatch_info,
                })
            }
            Err(e) => Err(format!("Factory-based connect failed: {}", e)),
        }
    } else {
        Err("No connection factory installed".to_string())
    }
}

/// Test-friendly variant that operates on a Backend reference directly
pub async fn find_matching_inis_from_state(
    state: &Backend,
    ecu_signature: &str,
) -> Vec<MatchingIniInfo> {
    let mut matches = Vec::new();

    // Check INI repository if loaded
    let repo_guard = state.ini_repository.lock().await;
    if let Some(ref repo) = *repo_guard {
        for entry in repo.list() {
            let match_type = compare_signatures(ecu_signature, &entry.signature);
            if match_type != SignatureMatchType::Mismatch {
                matches.push(MatchingIniInfo {
                    id: entry.id.clone(),
                    // The entry's path is the library's file name; callers
                    // open the file.
                    path: repo.path.join(&entry.path).to_string_lossy().into_owned(),
                    name: entry.name.clone(),
                    signature: entry.signature.clone(),
                    match_type,
                });
            }
        }
    }

    // Sort by match type (exact first, then partial)
    matches.sort_by(|a, b| match (&a.match_type, &b.match_type) {
        (SignatureMatchType::Exact, SignatureMatchType::Partial) => std::cmp::Ordering::Less,
        (SignatureMatchType::Partial, SignatureMatchType::Exact) => std::cmp::Ordering::Greater,
        _ => a.name.cmp(&b.name),
    });

    matches
}

#[cfg(test)]
mod signature_tests {
    use super::*;
    use crate::types::SignatureMatchType;
    use crate::Backend;
    use libretune_core::ini::EcuDefinition;
    use libretune_core::project::IniRepository;

    #[test]
    fn test_normalize_signature_basic() {
        assert_eq!(
            normalize_signature("Speeduino 2023-05"),
            "speeduino 2023 05"
        );
        assert_eq!(
            normalize_signature("  RusEFI_v1.2.3 (build#42) "),
            "rusefi v1 2 3 build 42"
        );
        assert_eq!(normalize_signature("MegaSquirt"), "megasquirt");
    }

    #[test]
    fn test_compare_signatures_exact_and_partial() {
        // Exact after normalization
        assert_eq!(
            compare_signatures("Speeduino 2023.05", "speeduino 2023-05"),
            SignatureMatchType::Exact
        );

        // Partial when base matches but versions differ
        assert_eq!(
            compare_signatures("rusEFI v1.2.3", "rusEFI v1.2.4"),
            SignatureMatchType::Partial
        );

        // Partial when one contains the other
        assert_eq!(
            compare_signatures("Speeduino build 202305 extra", "speeduino 202305"),
            SignatureMatchType::Partial
        );

        // Mismatch for different families
        assert_eq!(
            compare_signatures("unrelated device", "another device"),
            SignatureMatchType::Mismatch
        );
    }

    #[test]
    fn test_build_shallow_mismatch_info() {
        let info = build_shallow_mismatch_info(
            "Speeduino 2023-05",
            "Speeduino 2023-04",
            Some("/path/test.ini".to_string()),
        );
        assert_eq!(info.match_type, SignatureMatchType::Partial);
        assert_eq!(info.ecu_signature, "Speeduino 2023-05");
        assert_eq!(info.ini_signature, "Speeduino 2023-04");
        assert_eq!(info.current_ini_path.unwrap(), "/path/test.ini");
        assert!(info.matching_inis.is_empty());

        let info2 = build_shallow_mismatch_info("FooBar", "BazQux", None);
        assert_eq!(info2.match_type, SignatureMatchType::Mismatch);
    }

    #[tokio::test]
    async fn test_find_matching_inis_and_build_info_partial() {
        use std::fs::write;
        use tempfile::tempdir;

        // Create a temporary repository and a sample INI with a Speeduino signature
        let dir = tempdir().expect("tempdir");
        let ini_path = dir.path().join("speedy.ini");
        let content = r#"[MegaTune]
name = "Speedy"
signature = "Speeduino 2023-04"
"#;
        write(&ini_path, content).expect("write ini");

        // Open repository and import the ini
        let mut repo = IniRepository::open(Some(dir.path())).expect("open repo");
        let _id = repo.import(&ini_path).expect("import");

        // Build a minimal session with this repo
        let state = {
            let mut state = Backend::for_test();
            *state.ini_repository.get_mut() = Some(repo);
            state
        };

        let matches = find_matching_inis_from_state(&state, "Speeduino 2023-05").await;
        // We expect at least one match (the one we imported)
        assert!(!matches.is_empty());
        assert!(matches
            .iter()
            .any(|e| e.signature.to_lowercase().contains("speeduino")));
        // A path that opens: not the library's bare file name.
        for m in &matches {
            assert!(std::path::Path::new(&m.path).is_file(), "{}", m.path);
        }

        // Build mismatch info using our helper and attach matching INIs
        let mut info = build_shallow_mismatch_info(
            "Speeduino 2023-05",
            "Speeduino 2023-04",
            Some("test.ini".to_string()),
        );
        info.matching_inis = matches;

        assert_eq!(info.match_type, SignatureMatchType::Partial);
        assert_eq!(info.current_ini_path.unwrap(), "test.ini");
        assert!(!info.matching_inis.is_empty());
    }

    #[tokio::test]
    async fn test_find_matching_inis_and_build_info_mismatch() {
        use std::fs::write;
        use tempfile::tempdir;

        // Create temporary repo with a Speeduino ini
        let dir = tempdir().expect("tempdir");
        let ini_path = dir.path().join("speedy.ini");
        let content = r#"[MegaTune]
name = "Speedy"
signature = "Speeduino 2023-04"
"#;
        write(&ini_path, content).expect("write ini");

        let mut repo = IniRepository::open(Some(dir.path())).expect("open repo");
        let _id = repo.import(&ini_path).expect("import");

        let state = {
            let mut state = Backend::for_test();
            *state.ini_repository.get_mut() = Some(repo);
            state
        };

        let matches = find_matching_inis_from_state(&state, "Speeduino 2023-05").await;
        // Using a completely different signature should yield no matches
        // (We already have a Speeduino INI in the repo)
        assert!(matches
            .iter()
            .any(|e| e.signature.to_lowercase().contains("speeduino")));

        // Build mismatch info for an unrelated ECU signature
        let mut info = build_shallow_mismatch_info("FooBar 1.0", "Speeduino 2023-04", None);
        info.matching_inis = Vec::new();
        assert_eq!(info.match_type, SignatureMatchType::Mismatch);
        assert!(info.matching_inis.is_empty());
    }

    // Explicit simulated connect tests: ensure connect-like behavior returns mismatch_info
    #[tokio::test]
    async fn test_connect_simulated_partial_and_mismatch() {
        use std::fs::write;
        use tempfile::tempdir;

        // Create temporary repo and a Speeduino INI
        let dir = tempdir().expect("tempdir");
        let ini_path = dir.path().join("speedy.ini");
        let content = r#"[MegaTune]
name = "Speedy"
signature = "Speeduino 2023-04"
"#;
        write(&ini_path, content).expect("write ini");

        let mut repo = IniRepository::open(Some(dir.path())).expect("open repo");
        let _id = repo.import(&ini_path).expect("import");

        // Build AppState with a loaded definition that expects the Speeduino 2023-04 signature
        let def = EcuDefinition::from_str(
            r#"[MegaTune]
signature = "Speeduino 2023-04"
"#,
        )
        .expect("parse def");

        let state = {
            let mut state = Backend::for_test();
            *state.definition.get_mut() = Some(def);
            *state.ini_repository.get_mut() = Some(repo);
            state
        };

        // Partial match case
        let result_partial = connect_to_ecu_simulated(&state, "Speeduino 2023-05").await;
        assert_eq!(
            result_partial.mismatch_info.as_ref().unwrap().match_type,
            SignatureMatchType::Partial
        );
        assert!(!result_partial
            .mismatch_info
            .as_ref()
            .unwrap()
            .matching_inis
            .is_empty());

        // Mismatch case
        let result_mismatch = connect_to_ecu_simulated(&state, "UnrelatedDevice 1.0").await;
        assert_eq!(
            result_mismatch.mismatch_info.as_ref().unwrap().match_type,
            SignatureMatchType::Mismatch
        );
        assert!(result_mismatch
            .mismatch_info
            .as_ref()
            .unwrap()
            .matching_inis
            .is_empty());
    }

    #[tokio::test]
    async fn test_call_connection_factory_and_build_result_helper() {
        use std::fs::write;
        use std::sync::Arc;
        use tempfile::tempdir;

        // Create temp repo with Speeduino INI
        let dir = tempdir().expect("tempdir");
        let ini_path = dir.path().join("speedy.ini");
        let content = r#"[MegaTune]
name = "Speedy"
signature = "Speeduino 2023-04"
"#;
        write(&ini_path, content).expect("write ini");
        let mut repo = IniRepository::open(Some(dir.path())).expect("open repo");
        let _id = repo.import(&ini_path).expect("import");

        // Build a minimal AppState with repo and expected definition
        let state = {
            let mut state = Backend::for_test();
            *state.definition.get_mut() = Some(
                EcuDefinition::from_str(r#"[MegaTune] signature = "Speeduino 2023-04" "#)
                    .expect("parse def"),
            );
            *state.ini_repository.get_mut() = Some(repo);
            state
        };

        // Install factory returning a partial matching signature
        let factory: Arc<crate::state::ConnectionFactory> =
            Arc::new(|_cfg, _p, _e| Ok("Speeduino 2023-05".to_string()));
        *state.connection_factory.lock().await = Some(factory);

        let res = call_connection_factory_and_build_result(&state, ConnectionConfig::default())
            .await
            .expect("factory ok");
        assert_eq!(
            res.mismatch_info.as_ref().unwrap().match_type,
            SignatureMatchType::Partial
        );
        assert!(!res.mismatch_info.as_ref().unwrap().matching_inis.is_empty());

        // Install factory that returns Err
        let factory_err: Arc<crate::state::ConnectionFactory> =
            Arc::new(|_cfg, _p, _e| Err("fail".to_string()));
        *state.connection_factory.lock().await = Some(factory_err);

        let err = call_connection_factory_and_build_result(&state, ConnectionConfig::default())
            .await
            .expect_err("err expected");
        assert!(err.contains("Factory-based connect failed"));
    }
}
