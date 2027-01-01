//! TunerStudio project import preview & import commands.

use crate::types::{ConnectionSettingsResponse, CurrentProjectInfo};
use crate::{Backend, BackendResult};
use libretune_core::project::Project;
use serde::Serialize;

/// Preview data for a TS project import
#[derive(Debug, Clone, Serialize)]
pub struct TsImportPreview {
    pub project_name: String,
    pub ini_file: Option<String>,
    pub has_tune: bool,
    pub restore_point_count: usize,
    pub has_pc_variables: bool,
    pub connection_port: Option<String>,
    pub connection_baud: Option<u32>,
}

impl Backend {
    /// Preview a TS project before importing
    pub async fn preview_tunerstudio_import(&self, path: String) -> BackendResult<TsImportPreview> {
        use libretune_core::project::Properties;

        let ts_path = std::path::Path::new(&path);

        // Look for project.properties in projectCfg subfolder
        let project_props_path = ts_path.join("projectCfg").join("project.properties");
        if !project_props_path.exists() {
            return Err("Not a valid TS project: project.properties not found"
                .to_string()
                .into());
        }

        let project_props = Properties::load(&project_props_path)
            .map_err(|e| format!("Failed to read project: {}", e))?;

        // Extract project name
        let project_name = project_props
            .get("projectName")
            .cloned()
            .unwrap_or_else(|| {
                ts_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported Project".to_string())
            });

        let ini_file = project_props.get("ecuConfigFile").cloned();

        let tune_path = ts_path.join("CurrentTune.msq");
        let has_tune = tune_path.exists();

        let restore_dir = ts_path.join("restorePoints");
        let restore_point_count = if restore_dir.exists() {
            std::fs::read_dir(&restore_dir)
                .map(|entries| {
                    entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.path().extension().is_some_and(|ext| ext == "msq"))
                        .count()
                })
                .unwrap_or(0)
        } else {
            0
        };

        let pc_path = ts_path.join("projectCfg").join("pcVariableValues.msq");
        let has_pc_variables = pc_path.exists();

        let connection_port = project_props.get("commPort").cloned();
        let connection_baud = project_props.get_i32("baudRate").map(|v| v as u32);

        Ok(TsImportPreview {
            project_name,
            ini_file,
            has_tune,
            restore_point_count,
            has_pc_variables,
            connection_port,
            connection_baud,
        })
    }

    /// Import a TS project
    pub async fn import_tunerstudio_project(
        &self,
        source_path: String,
    ) -> BackendResult<CurrentProjectInfo> {
        let _switch = self.project_switch.lock().await;
        self.save_open_project().await?;
        let project = Project::import_tunerstudio(&source_path, Some(&self.projects_dir()))
            .map_err(|e| format!("Failed to import TS project: {}", e))?;
        let lock = self.lock_project(&project.path).await?;

        let response = CurrentProjectInfo {
            name: project.config.name.clone(),
            path: project.path.to_string_lossy().to_string(),
            signature: project.config.signature.clone(),
            has_tune: project.current_tune.is_some(),
            tune_modified: project.dirty,
            connection: ConnectionSettingsResponse {
                port: project.config.connection.port.clone(),
                baud_rate: project.config.connection.baud_rate,
                auto_connect: project.config.settings.auto_connect,
            },
        };

        let _transition = self.connection_transition.lock().await;
        self.let_project_go().await;
        *self.current_project.lock().await = Some(project);
        *self.project_lock.lock().await = lock;

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::TuneFile;
    use std::path::Path;

    /// A project folder as the other tuning app lays it out.
    fn ts_project(root: &Path) -> std::path::PathBuf {
        let ts = root.join("NA6");
        let cfg = ts.join("projectCfg");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(
            cfg.join("project.properties"),
            "projectName=NA6 Miata\necuConfigFile=mainController.ini\ncommPort=/dev/ttyUSB0\nbaudRate=115200\n",
        )
        .unwrap();
        std::fs::write(cfg.join("mainController.ini"), TEST_INI).unwrap();
        std::fs::write(cfg.join("pcVariableValues.msq"), "").unwrap();
        TuneFile::new("loader test 1")
            .save(ts.join("CurrentTune.msq"))
            .unwrap();
        let restore = ts.join("restorePoints");
        std::fs::create_dir_all(&restore).unwrap();
        for file in ["one.msq", "two.msq", "notes.txt"] {
            std::fs::write(restore.join(file), "").unwrap();
        }
        ts
    }

    #[tokio::test]
    async fn the_preview_reports_what_an_import_would_bring() {
        let session = Backend::for_test();
        let ts = ts_project(&session.app_data_dir());

        let preview = session
            .preview_tunerstudio_import(ts.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(preview.project_name, "NA6 Miata");
        assert_eq!(preview.ini_file.as_deref(), Some("mainController.ini"));
        assert!(preview.has_tune);
        assert_eq!(preview.restore_point_count, 2);
        assert!(preview.has_pc_variables);
        assert_eq!(preview.connection_port.as_deref(), Some("/dev/ttyUSB0"));
        assert_eq!(preview.connection_baud, Some(115_200));
    }

    #[tokio::test]
    async fn a_folder_without_project_properties_is_not_a_project() {
        let session = Backend::for_test();
        let expected = "Not a valid TS project: project.properties not found";
        let dir = session.app_data_dir().to_string_lossy().into_owned();

        let err = session
            .preview_tunerstudio_import(dir.clone())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), expected);
        let err = session.import_tunerstudio_project(dir).await.err().unwrap();
        assert!(err.to_string().contains(expected), "{err}");
    }

    #[tokio::test]
    async fn importing_creates_the_project_in_the_projects_folder_and_selects_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let ts = ts_project(&session.app_data_dir());

        let info = session
            .import_tunerstudio_project(ts.to_string_lossy().into_owned())
            .await
            .unwrap();

        assert_eq!(info.name, "NA6 Miata");
        assert_eq!(info.signature, "loader test 1");
        assert!(Path::new(&info.path).starts_with(session.projects_dir()));
        assert_eq!(
            session
                .current_project
                .lock()
                .await
                .as_ref()
                .unwrap()
                .config
                .name,
            "NA6 Miata"
        );
        assert_eq!(session.list_projects().await.unwrap().len(), 1);
        // The source folder is left as it was.
        assert!(ts.join("projectCfg").join("project.properties").exists());
    }
}
