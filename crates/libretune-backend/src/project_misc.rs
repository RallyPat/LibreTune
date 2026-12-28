//! Miscellaneous project commands: MSQ info preview, project deletion.

use crate::{Backend, BackendResult};
use libretune_core::project::Project;
use libretune_core::tune::TuneFile;

impl Backend {
    /// Get info about an MSQ file without fully loading it (for the open dialog preview)
    pub async fn get_msq_info(&self, path: String) -> BackendResult<serde_json::Value> {
        let file_path = std::path::Path::new(&path);
        if !file_path.exists() {
            return Err("File not found".to_string().into());
        }

        let tune = TuneFile::load(file_path).map_err(|e| format!("Failed to read MSQ: {}", e))?;

        let mut info = serde_json::Map::new();
        info.insert(
            "signature".to_string(),
            serde_json::Value::String(tune.signature.clone()),
        );
        info.insert(
            "version".to_string(),
            serde_json::Value::String(tune.version.clone()),
        );
        info.insert(
            "file_name".to_string(),
            serde_json::Value::String(
                file_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string(),
            ),
        );
        info.insert(
            "file_size".to_string(),
            serde_json::Value::Number(serde_json::Number::from(
                std::fs::metadata(file_path).map(|m| m.len()).unwrap_or(0),
            )),
        );

        // Count constants
        let constant_count = tune.constants.len();
        info.insert(
            "constant_count".to_string(),
            serde_json::Value::Number(serde_json::Number::from(constant_count)),
        );

        // INI metadata if present
        if let Some(ref meta) = tune.ini_metadata {
            info.insert(
                "ini_name".to_string(),
                serde_json::Value::String(meta.name.clone()),
            );
            info.insert(
                "saved_at".to_string(),
                serde_json::Value::String(meta.saved_at.clone()),
            );
        }

        // Author and description
        if let Some(ref author) = tune.author {
            info.insert(
                "author".to_string(),
                serde_json::Value::String(author.to_string()),
            );
        }
        if let Some(ref desc) = tune.description {
            info.insert(
                "description".to_string(),
                serde_json::Value::String(desc.to_string()),
            );
        }

        Ok(serde_json::Value::Object(info))
    }

    /// Delete a project and all its files
    pub async fn delete_project(&self, project_name: String) -> BackendResult<()> {
        // Resolve the project by the name it records, not by assuming its directory
        // is named after it. `Project::create` sanitises the display name for the
        // filesystem, and a project directory can be copied or renamed on disk, so
        // the folder name and `project.json`'s `name` are not always equal.
        // `list_projects` already reports both, and the UI lists projects from it,
        // so resolving through it deletes exactly what the user selected.
        //
        // Fall back to the old name-joined path if the project is not in the list
        // (e.g. an unreadable `project.json`), preserving the previous behaviour.
        // Exactly one plain folder name: `MX5/projectCfg` would otherwise
        // delete a folder inside another project, and the open-project check
        // below, which compares names, would not notice.
        let mut components = std::path::Path::new(&project_name).components();
        let single_name = matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(_)), None)
        );
        if project_name.trim().is_empty() || !single_name {
            return Err("Invalid project name".to_string().into());
        }

        let project_path = match Project::list_projects_in(&self.projects_dir()) {
            Ok(projects) => projects
                .into_iter()
                .find(|p| p.name == project_name)
                .map(|p| p.path)
                .unwrap_or_else(|| self.projects_dir().join(&project_name)),
            Err(_) => self.projects_dir().join(&project_name),
        };

        if !project_path.exists() {
            return Err(format!("Project '{}' not found", project_name).into());
        }

        // Nor one that another copy of the app has open. Taken before the
        // open project is looked at: opening one takes them in this order.
        let _lock = self.lock_project(&project_path).await?;

        // Don't allow deleting the currently open project
        let proj_guard = self.current_project.lock().await;
        if let Some(ref proj) = *proj_guard {
            if proj.config.name == project_name {
                return Err("Cannot delete the currently open project. Close it first."
                    .to_string()
                    .into());
            }
        }
        drop(proj_guard);

        std::fs::remove_dir_all(&project_path)
            .map_err(|e| format!("Failed to delete project: {}", e))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;
    use libretune_core::tune::{TuneFile, TuneValue};

    #[tokio::test]
    async fn msq_info_describes_a_saved_tune() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("base.msq");
        let mut tune = TuneFile::new("speeduino 202501");
        tune.author = Some("tester".into());
        tune.constants
            .insert("reqFuel".into(), TuneValue::Scalar(12.0));
        tune.constants
            .insert("nCylinders".into(), TuneValue::Scalar(4.0));
        tune.save(&path).unwrap();

        let info = Backend::for_test()
            .get_msq_info(path.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(info["signature"], "speeduino 202501");
        assert_eq!(info["file_name"], "base.msq");
        assert_eq!(info["constant_count"], 2);
        assert_eq!(info["author"], "tester");
        assert!(info["file_size"].as_u64().unwrap() > 0);
    }

    #[tokio::test]
    async fn msq_info_for_a_missing_file_is_an_error() {
        let err = Backend::for_test()
            .get_msq_info("/nonexistent/base.msq".into())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "File not found");
    }

    #[tokio::test]
    async fn deleting_refuses_names_that_are_not_a_plain_folder_name() {
        let session = Backend::for_test();
        for name in [
            "",
            "   ",
            "../escape",
            "/absolute",
            ".",
            "MX5/projectCfg",
            "a/b/c",
        ] {
            let err = session.delete_project(name.into()).await.unwrap_err();
            assert_eq!(err.to_string(), "Invalid project name", "{name:?}");
        }
    }

    #[tokio::test]
    async fn deleting_a_project_that_does_not_exist_is_an_error() {
        let name = format!("no-such-project-{}", std::process::id());
        let err = Backend::for_test()
            .delete_project(name.clone())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), format!("Project '{name}' not found"));
    }

    #[tokio::test]
    async fn deleting_removes_the_project_found_by_its_recorded_name() {
        let session = Backend::for_test();
        let ini = session.app_data_dir().join("source.ini");
        std::fs::write(&ini, crate::test_fixtures::TEST_INI).unwrap();
        // `Project::create` sanitises the name for the folder, so the folder
        // and the recorded name differ.
        let project = libretune_core::project::Project::create(
            "Car: one",
            &ini,
            "loader test 1",
            Some(&session.projects_dir()),
        )
        .unwrap();
        let keep = libretune_core::project::Project::create(
            "Keep",
            &ini,
            "loader test 1",
            Some(&session.projects_dir()),
        )
        .unwrap();

        session.delete_project("Car: one".into()).await.unwrap();

        assert!(!project.path.exists());
        assert!(keep.path.exists());
    }

    #[tokio::test]
    async fn the_open_project_cannot_be_deleted() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let ini = session.app_data_dir().join("source.ini");
        std::fs::write(&ini, crate::test_fixtures::TEST_INI).unwrap();
        let project = libretune_core::project::Project::create(
            "Open One",
            &ini,
            "loader test 1",
            Some(&session.projects_dir()),
        )
        .unwrap();
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        let err = session.delete_project("Open One".into()).await.unwrap_err();

        assert_eq!(
            err.to_string(),
            "Cannot delete the currently open project. Close it first."
        );
        assert!(project.path.exists());
    }
}
