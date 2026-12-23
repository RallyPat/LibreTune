//! Local INI repository.

use crate::{Backend, BackendResult};
use libretune_core::project::IniRepository;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
pub struct IniEntryResponse {
    pub id: String,
    pub name: String,
    pub signature: String,
    pub path: String,
}

impl Backend {
    /// Initialize the INI repository for managing ECU definition files.
    pub async fn init_ini_repository(&self) -> BackendResult<String> {
        let repo = IniRepository::open(Some(&self.host.ini_repository_dir()))
            .map_err(|e| format!("Failed to open INI repository: {}", e))?;

        let path = repo.path.to_string_lossy().to_string();

        let mut guard = self.ini_repository.lock().await;
        *guard = Some(repo);

        Ok(path)
    }

    /// List INIs in the repository
    pub async fn list_repository_inis(&self) -> BackendResult<Vec<IniEntryResponse>> {
        let guard = self.ini_repository.lock().await;
        let repo = guard
            .as_ref()
            .ok_or_else(|| "INI repository not initialized".to_string())?;

        Ok(repo
            .list()
            .iter()
            .map(|e| IniEntryResponse {
                id: e.id.clone(),
                name: e.name.clone(),
                signature: e.signature.clone(),
                // The index keeps the library's file name; callers open it.
                path: repo.path.join(&e.path).to_string_lossy().into_owned(),
            })
            .collect())
    }

    /// Import an INI file into the local repository.
    pub async fn import_ini(&self, source_path: String) -> BackendResult<IniEntryResponse> {
        let mut guard = self.ini_repository.lock().await;
        let repo = guard
            .as_mut()
            .ok_or_else(|| "INI repository not initialized".to_string())?;

        let id = repo
            .import(Path::new(&source_path))
            .map_err(|e| format!("Failed to import INI: {}", e))?;

        let entry = repo
            .get(&id)
            .ok_or_else(|| "Failed to get imported INI".to_string())?;

        Ok(IniEntryResponse {
            id: entry.id.clone(),
            name: entry.name.clone(),
            signature: entry.signature.clone(),
            path: repo.path.join(&entry.path).to_string_lossy().into_owned(),
        })
    }

    /// Scan a directory for INI files and import them all.
    pub async fn scan_for_inis(&self, directory: String) -> BackendResult<Vec<String>> {
        let mut guard = self.ini_repository.lock().await;
        let repo = guard
            .as_mut()
            .ok_or_else(|| "INI repository not initialized".to_string())?;

        Ok(repo
            .scan_directory(Path::new(&directory))
            .map_err(|e| format!("Failed to scan directory: {}", e))?)
    }

    /// Remove an INI file from the repository.
    pub async fn remove_ini(&self, id: String) -> BackendResult<()> {
        let mut guard = self.ini_repository.lock().await;
        let repo = guard
            .as_mut()
            .ok_or_else(|| "INI repository not initialized".to_string())?;

        Ok(repo
            .remove(&id)
            .map_err(|e| format!("Failed to remove INI: {}", e))?)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use crate::Backend;

    #[tokio::test]
    async fn nothing_works_before_the_repository_is_opened() {
        let session = Backend::for_test();
        let expected = "INI repository not initialized";

        let err = |e: crate::BackendError| e.to_string();
        assert_eq!(
            err(session.list_repository_inis().await.err().unwrap()),
            expected
        );
        assert_eq!(
            err(session.import_ini("x.ini".into()).await.err().unwrap()),
            expected
        );
        assert_eq!(
            err(session.scan_for_inis(".".into()).await.err().unwrap()),
            expected
        );
        assert_eq!(
            err(session.remove_ini("x".into()).await.unwrap_err()),
            expected
        );
        // Matching is a lookup, not an action: with no repository there is
        // simply nothing to match.
        assert!(session
            .find_matching_inis("loader test 1".into())
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn an_ini_is_imported_listed_matched_and_removed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let path = session.init_ini_repository().await.unwrap();
        assert!(std::path::Path::new(&path).is_dir());
        assert!(session.list_repository_inis().await.unwrap().is_empty());
        let source = session.app_data_dir().join("loader.ini");
        std::fs::write(&source, TEST_INI).unwrap();

        let entry = session
            .import_ini(source.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(entry.signature, "loader test 1");
        // Paths that open, not the library's bare file names.
        assert!(
            std::path::Path::new(&entry.path).is_file(),
            "{}",
            entry.path
        );
        let listed = session.list_repository_inis().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, entry.id);
        assert_eq!(listed[0].path, entry.path);
        let matches = session
            .find_matching_inis("loader test 1".into())
            .await
            .unwrap();
        assert!(matches.iter().any(|m| m.signature == "loader test 1"));

        session.remove_ini(entry.id.clone()).await.unwrap();
        assert!(session.list_repository_inis().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn scanning_a_folder_imports_the_inis_in_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        session.init_ini_repository().await.unwrap();
        let folder = session.app_data_dir().join("downloads");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("one.ini"), TEST_INI).unwrap();
        std::fs::write(folder.join("readme.txt"), "not an ini").unwrap();

        let imported = session
            .scan_for_inis(folder.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(imported.len(), 1, "{imported:?}");
        assert_eq!(session.list_repository_inis().await.unwrap().len(), 1);
    }
}
