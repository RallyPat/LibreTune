//! Whether a signature an ECU reports is the one a definition is for.

/// `s` for comparing: lowercase, with any run of spaces and punctuation as
/// one space.
pub fn normalize_signature(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Whether `ecu` is the firmware the definition with the signature `ini` is
/// for: the same signature but for case and punctuation, one that starts
/// with the definition's `signaturePrefix` (msEnvelope_1.0 §3.4), or one
/// that ends in the same build hash (rusEFI's do).
pub fn is_same_firmware(ecu: &str, ini: &str, prefix: Option<&str>) -> bool {
    let (ecu, ini) = (normalize_signature(ecu), normalize_signature(ini));
    if ecu == ini {
        return true;
    }
    let prefix = prefix.map(normalize_signature).unwrap_or_default();
    if !prefix.is_empty() && ecu.starts_with(&prefix) {
        return true;
    }
    match (ecu.split(' ').next_back(), ini.split(' ').next_back()) {
        (Some(a), Some(b)) => a.len() > 6 && a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_same_firmware, normalize_signature};

    #[test]
    fn case_and_punctuation_dont_count() {
        assert_eq!(
            normalize_signature(" rusEFI  2024.02-x_1 "),
            "rusefi 2024 02 x 1"
        );
        assert!(is_same_firmware(
            "Speeduino-2025.01",
            "speeduino 2025.01",
            None
        ));
        assert!(!is_same_firmware(
            "speeduino 202501",
            "speeduino 202402",
            None
        ));
        assert!(!is_same_firmware("", "speeduino 202402", Some("")));
    }

    #[test]
    fn a_prefix_or_the_same_build_is_enough() {
        assert!(is_same_firmware(
            "rusEFI main.2025",
            "rusEFI main.2024",
            Some("rusEFI main")
        ));
        assert!(!is_same_firmware(
            "FOME main.2025",
            "rusEFI main.2024",
            Some("rusEFI main")
        ));
        assert!(is_same_firmware(
            "rusEFI a.12345678",
            "rusEFI b.12345678",
            None
        ));
        assert!(!is_same_firmware("rusEFI a.2025", "rusEFI b.2025", None));
    }
}
