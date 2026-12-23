//! Project Management
//!
//! Handles LibreTune projects which bundle an ECU definition (INI file),
//! tune files, data logs, and project settings together.
//!
//! ## Project Structure
//!
//! A project is a folder containing:
//! ```text
//! [ProjectName]/
//! ├── project.json          # Project metadata and settings
//! ├── CurrentTune.msq       # Auto-saved current tune (TS-compatible)
//! ├── datalogs/             # Data log files
//! ├── dashboards/           # Dashboard configurations
//! ├── restorePoints/        # Timestamped tune backups
//! └── projectCfg/
//!     ├── definition.ini    # Copy of ECU definition file
//!     ├── pcVariableValues.msq  # PC variable values
//!     └── custom.ini        # Optional user overrides
//! ```
//!
//! This matches TS project layout for familiarity.

pub mod math_channels;
mod online_repository;
#[allow(clippy::module_inception)]
mod project;
mod properties;
mod repository;
mod version_control;

pub use math_channels::{
    collect_expression_variables, formula_completions, formula_names, load_math_channels,
    math_channel_evaluation_order, recent_trace, save_math_channels, FormulaCompletion,
    UserMathChannel, MATH_FUNCTIONS,
};
pub use online_repository::{BundleSignature, IniSource, OnlineIniEntry, OnlineIniRepository};
pub use project::{
    ConnectionSettings, Project, ProjectConfig, ProjectInfo, ProjectSettings, RestorePointInfo,
};
pub use properties::Properties;
pub use repository::{IniEntry, IniRepository};
pub use version_control::{
    format_commit_message, BranchInfo, CommitDiff, CommitInfo, TuneChange, VersionControl,
};
