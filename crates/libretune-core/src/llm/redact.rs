//! Takes API keys out of text before it is shown or saved.
//!
//! A failed request's error is shown in the chat, and chats are kept in the
//! project, which people share. A key can get into one from the address of
//! the request or from a server that repeats what it was sent.

/// What stands where a key was. No space in it, so a second pass finds the
/// whole of it.
const HIDDEN: &str = "[removed]";

/// Address parameters that carry a key.
const KEY_PARAMETERS: &[&str] = &["key", "api_key", "apikey", "access_token", "token"];

/// `text` without `secret`, and without the value of any key in an address
/// (`?key=…`), whoever's it is.
pub fn strip_keys(text: &str, secret: &str) -> String {
    let secret = secret.trim();
    // A local server's stand-in key ("x") may be part of any word.
    let mut out = if secret.len() >= 6 {
        text.replace(secret, HIDDEN)
    } else {
        text.to_string()
    };
    for name in KEY_PARAMETERS {
        for lead in ['?', '&'] {
            let start = format!("{lead}{name}=");
            let mut from = 0;
            while let Some(at) = out[from..].find(&start) {
                let value = from + at + start.len();
                let end = out[value..]
                    .find(|c: char| {
                        c == '&' || c == '#' || c.is_whitespace() || "\"')>".contains(c)
                    })
                    .map_or(out.len(), |n| value + n);
                if out[value..end] != *HIDDEN {
                    out.replace_range(value..end, HIDDEN);
                }
                from = value;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::strip_keys;

    #[test]
    fn keys_are_taken_out_wherever_they_stand() {
        assert_eq!(
            strip_keys("bad key sk-abc123: 'sk-abc123'", "sk-abc123"),
            "bad key [removed]: '[removed]'"
        );
        // Another key than the one in use, as an old chat may hold.
        assert_eq!(
            strip_keys(
                "error for url (https://x.test/v1?alt=a&key=AIzaOLD&n=1) and ?key=AIzaB",
                "AIzaNEW"
            ),
            "error for url (https://x.test/v1?alt=a&key=[removed]&n=1) and ?key=[removed]"
        );
        // Not a key: too short to tell from a word, or no address.
        let plain = "the monkey=1 box? key = 2";
        assert_eq!(strip_keys(plain, "x"), plain);
        assert_eq!(strip_keys(plain, ""), plain);
        let once = strip_keys("?key=AIza)", "");
        assert_eq!(strip_keys(&once, ""), once);
    }
}
