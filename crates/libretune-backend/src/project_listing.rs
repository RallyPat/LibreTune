//! Project listing commands: get path, list available projects.

use crate::{Backend, BackendResult};
use libretune_core::project::Project;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct ProjectInfoResponse {
    pub name: String,
    pub path: String,
    pub signature: String,
    pub modified: String,
}

impl Backend {
    /// Get the path to the projects directory
    pub async fn get_projects_path(&self) -> BackendResult<String> {
        let path = self.projects_dir();

        // Create if doesn't exist
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create projects directory: {}", e))?;

        Ok(path.to_string_lossy().to_string())
    }

    /// List all available projects
    pub async fn list_projects(&self) -> BackendResult<Vec<ProjectInfoResponse>> {
        let projects = Project::list_projects_in(&self.projects_dir())
            .map_err(|e| format!("Failed to list projects: {}", e))?;

        Ok(projects
            .into_iter()
            .map(|p| ProjectInfoResponse {
                name: p.name,
                path: p.path.to_string_lossy().to_string(),
                signature: p.signature,
                modified: p.modified,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::TEST_INI;
    use crate::Backend;
    use libretune_core::project::Project;

    #[tokio::test]
    async fn the_projects_folder_is_the_hosts_and_is_created_on_request() {
        let session = Backend::for_test();
        assert!(!session.projects_dir().exists());

        let path = session.get_projects_path().await.unwrap();

        assert_eq!(path, session.projects_dir().to_string_lossy());
        assert!(session.projects_dir().is_dir());
    }

    #[tokio::test]
    async fn projects_are_listed_with_their_recorded_name_and_signature() {
        let session = Backend::for_test();
        assert!(session.list_projects().await.unwrap().is_empty());
        let ini = session.app_data_dir().join("source.ini");
        std::fs::write(&ini, TEST_INI).unwrap();
        for name in ["First", "Second"] {
            Project::create(name, &ini, "loader test 1", Some(&session.projects_dir())).unwrap();
        }

        let mut listed = session.list_projects().await.unwrap();
        listed.sort_by(|a, b| a.name.cmp(&b.name));

        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "First");
        assert_eq!(listed[1].name, "Second");
        assert!(listed.iter().all(|p| p.signature == "loader test 1"));
        assert!(listed[0]
            .path
            .starts_with(&*session.projects_dir().to_string_lossy()));
    }
}
