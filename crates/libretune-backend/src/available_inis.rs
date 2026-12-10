//! get_available_inis command (extracted from lib.rs).

use crate::{Backend, BackendResult};

impl Backend {
    /// Lists all available ECU INI definition files in the definitions directory.
    ///
    /// Scans the app's definitions directory for .ini files that describe ECU protocols.
    ///
    /// Returns: Sorted vector of INI filenames
    pub async fn get_available_inis(&self) -> BackendResult<Vec<String>> {
        let mut inis = Vec::new();
        let definitions_dir = self.definitions_dir();
        println!("Scanning for INIs in: {:?}", definitions_dir);

        // Ensure definitions directory exists
        if !definitions_dir.exists() {
            let _ = std::fs::create_dir_all(&definitions_dir);
            println!("Created definitions directory: {:?}", definitions_dir);
            return Ok(inis); // Return empty list for new install
        }

        match std::fs::read_dir(&definitions_dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    if let Some(ext) = entry.path().extension() {
                        if ext.to_string_lossy().to_lowercase() == "ini" {
                            if let Some(name) = entry.file_name().to_str() {
                                inis.push(name.to_string());
                            }
                        }
                    }
                }
                println!("Found {} INI files", inis.len());
            }
            Err(e) => {
                println!("Failed to read definitions directory: {}", e);
                return Err(format!("Failed to read definitions directory: {}", e).into());
            }
        }
        inis.sort();
        Ok(inis)
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;

    #[tokio::test]
    async fn a_new_install_has_no_inis_and_gets_a_definitions_folder() {
        let session = Backend::for_test();

        assert!(session.get_available_inis().await.unwrap().is_empty());
        assert!(session.definitions_dir().is_dir());
    }

    #[tokio::test]
    async fn only_ini_files_are_listed_whatever_the_case_of_the_extension() {
        let session = Backend::for_test();
        let dir = session.definitions_dir();
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["speeduino.ini", "MS3.INI", "notes.txt", "ini"] {
            std::fs::write(dir.join(file), "").unwrap();
        }

        let mut inis = session.get_available_inis().await.unwrap();
        inis.sort();

        assert_eq!(inis, vec!["MS3.INI", "speeduino.ini"]);
    }
}
