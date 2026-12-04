//! The error a session operation returns.

/// Why a session operation failed. The message is shown to the user as is,
/// so the wording matches what the Tauri commands have always returned.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("No project open")]
    NoProject,
    /// The open project is not a git repository.
    #[error("no git repository")]
    NoGitRepository,
    #[error("{0}")]
    Failed(String),
}

impl SessionError {
    /// A failure described by `message`.
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

/// Tauri commands return `Result<_, String>`; this lets them use `?`.
impl From<SessionError> for String {
    fn from(error: SessionError) -> Self {
        error.to_string()
    }
}

pub type SessionResult<T> = Result<T, SessionError>;
