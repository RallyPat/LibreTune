//! The error a session operation returns.

/// Why a session operation failed. The message is shown to the user as is,
/// so the wording matches what the Tauri commands have always returned.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    #[error("No project open")]
    NoProject,
    /// The open project is not a git repository.
    #[error("no git repository")]
    NoGitRepository,
    #[error("{0}")]
    Failed(String),
}

impl BackendError {
    /// A failure described by `message`.
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

/// Lets code that reports errors as text use `?`; the text is kept as is.
impl From<String> for BackendError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for BackendError {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_string())
    }
}

/// Tauri commands return `Result<_, String>`; this lets them use `?`.
impl From<BackendError> for String {
    fn from(error: BackendError) -> Self {
        error.to_string()
    }
}

pub type BackendResult<T> = Result<T, BackendError>;
