//! Project struct and management functions

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::properties::Properties;
use crate::tune::TuneFile;

/// Project configuration stored in project.json
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// Config version for migrations
    pub version: String,

    /// Project display name
    pub name: String,

    /// When the project was created
    pub created: String,

    /// When the project was last modified
    pub modified: String,

    /// Relative path to ECU definition (usually projectCfg/definition.ini)
    pub ecu_definition: String,

    /// ECU signature from the INI file
    pub signature: String,

    /// Connection settings
    pub connection: ConnectionSettings,

    /// Project-specific settings
    pub settings: ProjectSettings,

    /// Active dashboard file (relative path)
    pub dashboard: Option<String>,
}

/// Connection/communication settings
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionSettings {
    /// Serial port name
    pub port: Option<String>,

    /// Baud rate
    pub baud_rate: u32,

    /// Connection timeout in milliseconds
    pub timeout_ms: u32,
}

/// Project behavior settings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSettings {
    /// Automatically load CurrentTune.msq on project open
    pub auto_load_tune: bool,

    /// Automatically save tune to CurrentTune.msq on close
    pub auto_save_tune: bool,

    /// Auto-connect on project open
    pub auto_connect: bool,

    /// Maximum number of restore points to keep (0 = unlimited)
    #[serde(default = "default_max_restore_points")]
    pub max_restore_points: u32,
}

fn default_max_restore_points() -> u32 {
    20
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            auto_load_tune: true,
            auto_save_tune: true,
            auto_connect: false,
            max_restore_points: default_max_restore_points(),
        }
    }
}

impl Default for ProjectConfig {
    fn default() -> Self {
        let now = Utc::now().to_rfc3339();
        Self {
            version: "1.0".to_string(),
            name: String::new(),
            created: now.clone(),
            modified: now,
            ecu_definition: "projectCfg/definition.ini".to_string(),
            signature: String::new(),
            connection: ConnectionSettings {
                port: None,
                baud_rate: 115200,
                timeout_ms: 1000,
            },
            settings: ProjectSettings::default(),
            dashboard: None,
        }
    }
}

/// A LibreTune project
#[derive(Debug)]
pub struct Project {
    /// Project folder path
    pub path: PathBuf,

    /// Project configuration
    pub config: ProjectConfig,

    /// Currently loaded tune (if any)
    pub current_tune: Option<TuneFile>,

    /// Whether the project has unsaved changes
    pub dirty: bool,
}

impl Project {
    /// Get the default projects directory
    pub fn projects_dir() -> io::Result<PathBuf> {
        let base = dirs::document_dir()
            .or_else(dirs::home_dir)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Could not find home directory")
            })?;
        Ok(base.join("LibreTuneProjects"))
    }

    /// Create a new project
    ///
    /// # Arguments
    /// * `name` - Project name (used as folder name)
    /// * `ini_source` - Path to INI file to copy into project
    /// * `signature` - ECU signature from the INI
    /// * `parent_dir` - Optional parent directory (defaults to projects_dir)
    pub fn create(
        name: &str,
        ini_source: &Path,
        signature: &str,
        parent_dir: Option<&Path>,
    ) -> io::Result<Self> {
        let parent = match parent_dir {
            Some(p) => p.to_path_buf(),
            None => Self::projects_dir()?,
        };

        // Sanitize project name for filesystem
        let safe_name: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect();

        let project_path = parent.join(&safe_name);

        // Don't overwrite existing project
        if project_path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Project '{}' already exists", name),
            ));
        }

        // Create directory structure
        fs::create_dir_all(&project_path)?;
        fs::create_dir_all(project_path.join("projectCfg"))?;
        fs::create_dir_all(project_path.join("datalogs"))?;
        fs::create_dir_all(project_path.join("dashboards"))?;

        // Copy INI file
        let ini_dest = project_path.join("projectCfg").join("definition.ini");
        fs::copy(ini_source, &ini_dest)?;

        // Create project config
        let now = Utc::now().to_rfc3339();
        let config = ProjectConfig {
            version: "1.0".to_string(),
            name: name.to_string(),
            created: now.clone(),
            modified: now,
            ecu_definition: "projectCfg/definition.ini".to_string(),
            signature: signature.to_string(),
            connection: ConnectionSettings::default(),
            settings: ProjectSettings::default(),
            dashboard: None,
        };

        let mut project = Project {
            path: project_path,
            config,
            current_tune: None,
            dirty: false,
        };

        // Save project.json
        project.save_config()?;

        Ok(project)
    }

    /// Open an existing project
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();

        // Load project.json
        let config_path = path.join("project.json");
        let config_content = fs::read_to_string(&config_path)?;
        let config: ProjectConfig = serde_json::from_str(&config_content).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("its project.json is damaged ({e}). Nothing in the folder was changed."),
            )
        })?;

        let mut project = Project {
            path,
            config,
            current_tune: None,
            dirty: false,
        };

        // Auto-load tune if enabled
        if project.config.settings.auto_load_tune {
            project.load_current_tune()?;
        }

        Ok(project)
    }

    /// The error for a tune file that is there and can't be read. The
    /// project must not open without it: the first save would put an empty
    /// tune in its place.
    fn damaged_tune(&self, why: io::Error) -> io::Error {
        let way_back = match self.list_restore_points().ok().and_then(|p| {
            // A restore point that is damaged too is no help.
            p.into_iter().find(|p| TuneFile::load(&p.path).is_ok())
        }) {
            Some(point) => format!(
                "To go back to the newest restore point, copy {} from the project's restorePoints folder over CurrentTune.msq.",
                point.filename
            ),
            None => "Put a good copy of the tune in its place, or move it out of the project's folder to start without a tune.".to_string(),
        };
        io::Error::new(
            why.kind(),
            format!("its tune, CurrentTune.msq, can't be read: {why}. The file was left as it is. {way_back}"),
        )
    }

    /// Import a TunerStudio project into LibreTune format
    ///
    /// Reads project.properties, vehicle.properties, and copies relevant files.
    /// Creates a new LibreTune project in the projects directory.
    ///
    /// # Arguments
    /// * `ts_project_path` - Path to the TunerStudio project folder
    /// * `target_dir` - Optional target directory (defaults to projects_dir)
    pub fn import_tunerstudio<P: AsRef<Path>>(
        ts_project_path: P,
        target_dir: Option<&Path>,
    ) -> io::Result<Self> {
        let ts_path = ts_project_path.as_ref();

        // Look for project.properties in projectCfg subfolder
        let project_props_path = ts_path.join("projectCfg").join("project.properties");
        if !project_props_path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Not a valid TS project: project.properties not found",
            ));
        }

        let project_props = Properties::load(&project_props_path)?;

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

        // Find the INI file
        let ini_filename = project_props
            .get("ecuConfigFile")
            .cloned()
            .unwrap_or_else(|| "mainController.ini".to_string());

        let ini_path = ts_path.join("projectCfg").join(&ini_filename);
        if !ini_path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("INI file not found: {}", ini_filename),
            ));
        }

        // Read signature from INI file (handle ISO-8859-1 encoding)
        let ini_bytes = fs::read(&ini_path)?;
        let ini_content = match String::from_utf8(ini_bytes.clone()) {
            Ok(s) => s,
            Err(_) => ini_bytes.iter().map(|&b| b as char).collect(),
        };
        let signature = extract_signature(&ini_content).unwrap_or_default();

        // Read before anything is created: a damaged tune must not leave
        // half a project behind.
        let ts_tune_path = ts_path.join("CurrentTune.msq");
        if ts_tune_path.exists() {
            TuneFile::load(&ts_tune_path).map_err(|e| {
                io::Error::new(e.kind(), format!("its CurrentTune.msq can't be read: {e}"))
            })?;
        }

        // Create the new LibreTune project
        let parent = target_dir
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| Self::projects_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let mut project = Self::create(&project_name, &ini_path, &signature, Some(&parent))?;

        // Carry the project's INI settings (`ecuSettings`, e.g.
        // `AFR|CAN_COMMANDS|CELSIUS|enablehardware_test|resetcontrol_adv|`).
        // They choose the INI's `#if` arms - units, `resetControl`'s options,
        // the Hardware Testing menu - and are read from `project.properties`
        // beside the project's INI when it is opened.
        if let Some(settings) = project_props.get("ecuSettings") {
            let mut props = Properties::new();
            props.set("ecuSettings".to_string(), settings.clone());
            props.save(project.path.join("projectCfg").join("project.properties"))?;
        }

        // Copy connection settings
        if let Some(port) = project_props.get("commPort") {
            project.config.connection.port = Some(port.clone());
        }
        if let Some(baud) = project_props.get_i32("baudRate") {
            project.config.connection.baud_rate = baud as u32;
        }

        // Copy CurrentTune.msq if it exists
        if ts_tune_path.exists() {
            let dest_tune_path = project.current_tune_path();
            fs::copy(&ts_tune_path, &dest_tune_path)?;
            project.load_current_tune()?;
        }

        // Copy pcVariableValues.msq if it exists
        let ts_pc_path = ts_path.join("projectCfg").join("pcVariableValues.msq");
        if ts_pc_path.exists() {
            let dest_pc_path = project.pc_variables_path();
            fs::copy(&ts_pc_path, &dest_pc_path)?;
            // Reload tune to pick up PC variables
            if project.current_tune.is_some() {
                project.load_current_tune()?;
            }
        }

        // Copy restore points if they exist
        let ts_restore_dir = ts_path.join("restorePoints");
        if ts_restore_dir.exists() {
            let dest_restore_dir = project.restore_points_dir();
            fs::create_dir_all(&dest_restore_dir)?;
            for entry in fs::read_dir(&ts_restore_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "msq") {
                    let dest = dest_restore_dir.join(path.file_name().unwrap());
                    fs::copy(&path, &dest)?;
                }
            }
        }

        // Save updated config
        project.save_config()?;

        Ok(project)
    }

    /// Save project configuration
    pub fn save_config(&mut self) -> io::Result<()> {
        self.config.modified = Utc::now().to_rfc3339();

        let config_path = self.path.join("project.json");
        let content = serde_json::to_string_pretty(&self.config)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        crate::safe_file::write(config_path, content)?;

        Ok(())
    }

    /// Get the path to the ECU definition INI
    pub fn ini_path(&self) -> PathBuf {
        self.path.join(&self.config.ecu_definition)
    }

    /// Get the path to CurrentTune.msq
    pub fn current_tune_path(&self) -> PathBuf {
        self.path.join("CurrentTune.msq")
    }

    /// Get the path to pcVariableValues.msq
    pub fn pc_variables_path(&self) -> PathBuf {
        self.path.join("projectCfg").join("pcVariableValues.msq")
    }

    /// Load the current tune from disk
    pub fn load_current_tune(&mut self) -> io::Result<()> {
        let tune_path = self.current_tune_path();
        if tune_path.exists() {
            self.current_tune = Some(TuneFile::load(&tune_path).map_err(|e| self.damaged_tune(e))?);

            // Also load PC variables if they exist. A tune LibreTune saved
            // has its own, newer than an imported project's file of them:
            // that one only adds what the tune lacks.
            let pc_path = self.pc_variables_path();
            if pc_path.exists() {
                if let Some(ref mut tune) = self.current_tune {
                    let own = tune
                        .ini_metadata
                        .is_some()
                        .then(|| tune.pc_variables.clone());
                    let read = tune.load_pc_variables(&pc_path);
                    if let Some(own) = own {
                        let named = &tune.constants;
                        tune.pc_variables
                            .retain(|name, _| !named.contains_key(name));
                        tune.pc_variables.extend(own);
                    }
                    if let Err(e) = read {
                        tracing::warn!("{} can't be read: {e}", pc_path.display());
                        // Out of the way, so this is said once. An empty one
                        // has nothing to keep.
                        if e.kind() == io::ErrorKind::InvalidData
                            && fs::metadata(&pc_path).is_ok_and(|m| m.len() > 0)
                        {
                            let _ = crate::safe_file::set_aside(&pc_path, "damaged");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Save the current tune to disk
    pub fn save_current_tune(&self) -> io::Result<()> {
        if let Some(ref tune) = self.current_tune {
            tune.save(self.current_tune_path())?;

            // Also save PC variables separately
            if !tune.pc_variables.is_empty() {
                let _ = tune.save_pc_variables(self.pc_variables_path(), &self.config.signature);
            }
        }
        Ok(())
    }

    /// Close project (saves if auto-save enabled)
    pub fn close(self) -> io::Result<()> {
        if self.config.settings.auto_save_tune {
            self.save_current_tune()?;
        }
        Ok(())
    }

    /// Get the restore points directory
    pub fn restore_points_dir(&self) -> PathBuf {
        self.path.join("restorePoints")
    }

    /// Create a restore point from the current tune
    ///
    /// Returns the path to the created restore point file.
    /// Format: `{ProjectName}_{YYYY-MM-DD_HH.MM.SS}.msq`
    pub fn create_restore_point(&self) -> io::Result<PathBuf> {
        let Some(ref tune) = self.current_tune else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "No tune loaded to create restore point from",
            ));
        };

        let restore_dir = self.restore_points_dir();
        fs::create_dir_all(&restore_dir)?;

        let mut at = Utc::now();
        let safe_name: String = self
            .config
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        // Generate timestamped filename. A second one within the same second
        // must not replace the first.
        let restore_path = loop {
            let name = format!("{}_{}.msq", safe_name, at.format("%Y-%m-%d_%H.%M.%S"));
            let path = restore_dir.join(name);
            if !path.exists() {
                break path;
            }
            at += chrono::Duration::seconds(1);
        };

        tune.save(&restore_path)?;

        Ok(restore_path)
    }

    /// List all restore points for this project
    pub fn list_restore_points(&self) -> io::Result<Vec<RestorePointInfo>> {
        let restore_dir = self.restore_points_dir();

        if !restore_dir.exists() {
            return Ok(Vec::new());
        }

        let mut points = Vec::new();

        for entry in fs::read_dir(&restore_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.extension().is_some_and(|e| e == "msq") {
                let filename = path.file_name().unwrap().to_string_lossy().to_string();
                let metadata = entry.metadata()?;

                // Prefer the timestamp in the filename; fall back to the file's
                // modified time so an unparseable name does not get "now" and
                // rank as the newest point (which pruning would then always
                // keep, deleting real backups instead).
                let timestamp = restore_point_created(&filename, &metadata);

                points.push(RestorePointInfo {
                    filename,
                    path: path.clone(),
                    created: timestamp,
                    size_bytes: metadata.len(),
                });
            }
        }

        // Sort by created date, newest first
        points.sort_by(|a, b| b.created.cmp(&a.created));

        Ok(points)
    }

    /// Resolve a restore-point filename received from the UI to the file it
    /// names inside `restorePoints/`.
    ///
    /// The filename arrives from the webview unvalidated, and `Path::join`
    /// follows `..`, nested segments and absolute paths (an absolute argument
    /// replaces the base outright), so a raw join could read or delete any
    /// file the process can reach (#440). A name is accepted only if it is a
    /// non-empty bare filename with no separator and no leading dot, and the
    /// file it resolves to really sits in the restore directory, which also
    /// rejects a symlink planted there.
    pub fn restore_point_path(&self, filename: &str) -> io::Result<PathBuf> {
        if !is_bare_filename(filename) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Invalid restore point name: {:?}", filename),
            ));
        }

        let restore_dir = self.restore_points_dir();
        let candidate = restore_dir.join(filename);
        if !candidate.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Restore point not found: {}", filename),
            ));
        }

        // Compare canonical forms so a symlink cannot point the name elsewhere.
        let canonical_file = fs::canonicalize(&candidate)?;
        let canonical_dir = fs::canonicalize(&restore_dir)?;
        if canonical_file.parent() != Some(canonical_dir.as_path()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "Restore point {} resolves outside the restore directory",
                    filename
                ),
            ));
        }

        Ok(candidate)
    }

    /// Load a restore point as the current tune
    pub fn load_restore_point(&mut self, filename: &str) -> io::Result<()> {
        let restore_path = self.restore_point_path(filename)?;

        self.current_tune = Some(TuneFile::load(&restore_path)?);
        self.dirty = true;

        Ok(())
    }

    /// Delete a restore point
    pub fn delete_restore_point(&self, filename: &str) -> io::Result<()> {
        let restore_path = self.restore_point_path(filename)?;

        fs::remove_file(restore_path)
    }

    /// Prune old restore points, keeping only the most recent N
    pub fn prune_restore_points(&self, keep_count: usize) -> io::Result<usize> {
        let points = self.list_restore_points()?;

        if points.len() <= keep_count {
            return Ok(0);
        }

        let mut deleted = 0;
        for point in points.into_iter().skip(keep_count) {
            if self.delete_restore_point(&point.filename).is_ok() {
                deleted += 1;
            }
        }

        Ok(deleted)
    }

    /// List all projects in the default projects directory
    pub fn list_projects() -> io::Result<Vec<ProjectInfo>> {
        Self::list_projects_in(&Self::projects_dir()?)
    }

    /// List the projects in `projects_dir`, newest first. A missing folder
    /// has no projects.
    pub fn list_projects_in(projects_dir: &Path) -> io::Result<Vec<ProjectInfo>> {
        if !projects_dir.exists() {
            return Ok(Vec::new());
        }

        let mut projects = Vec::new();

        for entry in fs::read_dir(projects_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                let config_path = path.join("project.json");
                if config_path.exists() {
                    if let Ok(content) = fs::read_to_string(&config_path) {
                        if let Ok(config) = serde_json::from_str::<ProjectConfig>(&content) {
                            projects.push(ProjectInfo {
                                name: config.name,
                                path: path.clone(),
                                signature: config.signature,
                                modified: config.modified,
                            });
                        }
                    }
                }
            }
        }

        // Sort by modified date, newest first
        projects.sort_by(|a, b| b.modified.cmp(&a.modified));

        Ok(projects)
    }
}

/// Summary info about a project (for listing)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    pub path: PathBuf,
    pub signature: String,
    pub modified: String,
}

/// Info about a restore point
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePointInfo {
    /// Filename of the restore point
    pub filename: String,
    /// Full path to the file
    pub path: PathBuf,
    /// When the restore point was created (parsed from filename or file metadata)
    pub created: String,
    /// File size in bytes
    pub size_bytes: u64,
}

/// Whether `name` is a bare filename: non-empty, no path separator of either
/// flavour, and not a relative `.`/`..` step. Checking the string directly
/// (rather than parsing components) keeps the rule the same on every host,
/// since a backslash is an ordinary byte on Unix.
fn is_bare_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && Path::new(name).file_name().is_some_and(|f| f == name)
}

/// Parse timestamp from restore point filename
///
/// Expected format: `{Name}_{YYYY-MM-DD_HH.MM.SS}.msq`
fn parse_restore_point_timestamp(filename: &str) -> Option<String> {
    // Expected suffix: _YYYY-MM-DD_HH.MM.SS.msq
    let without_ext = filename.strip_suffix(".msq").unwrap_or(filename);

    // The timestamp is the final `_YYYY-MM-DD_HH.MM.SS` segment. Split on the
    // underscore before the date so a project name containing underscores does
    // not confuse the search.
    let pos = without_ext.rfind('_')?;
    let date_part = &without_ext[..pos];
    let date_pos = date_part.rfind('_')?;
    let timestamp = &without_ext[date_pos + 1..];

    if timestamp.len() < 19 {
        return None;
    }
    let date = &timestamp[0..10];
    let time = timestamp[11..].replace('.', ":");

    // Validate the shape rather than trusting `len >= 19`: a renamed file such
    // as `backup_before_turbo.msq` can otherwise yield a garbage pseudo-date.
    // Digits where digits belong, dashes/colons where separators belong.
    let date_ok = date.len() == 10
        && date.as_bytes()[4] == b'-'
        && date.as_bytes()[7] == b'-'
        && date
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    let time_ok = time.len() == 8
        && time.as_bytes()[2] == b':'
        && time.as_bytes()[5] == b':'
        && time
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 2 || i == 5 || b.is_ascii_digit());

    if date_ok && time_ok {
        Some(format!("{}T{}Z", date, time))
    } else {
        None
    }
}

/// Render a filesystem timestamp as RFC 3339, for restore points whose name
/// carries no parseable timestamp. Falls back to the Unix epoch (not "now"),
/// so an unnamed/renamed point sorts as *oldest* rather than newest — the
/// opposite of the previous `Utc::now()` fallback, which made such files
/// immune to pruning and pushed genuine dated backups off the keep-list.
fn restore_point_created(filename: &str, metadata: &fs::Metadata) -> String {
    if let Some(ts) = parse_restore_point_timestamp(filename) {
        return ts;
    }
    metadata
        .modified()
        .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
        .unwrap_or_else(|_| chrono::DateTime::<Utc>::UNIX_EPOCH.to_rfc3339())
}

/// Extract the signature from an INI file content
fn extract_signature(content: &str) -> Option<String> {
    for line in content.lines() {
        let line = line.trim();
        if line.to_lowercase().starts_with("signature") {
            if let Some(eq_pos) = line.find('=') {
                let value = line[eq_pos + 1..].trim();
                // Remove quotes
                let value = value.trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::TuneValue;
    use std::env::temp_dir;

    #[test]
    fn test_parse_restore_point_timestamp() {
        // A well-formed name parses to the embedded timestamp...
        assert_eq!(
            parse_restore_point_timestamp("NA6_SPEEDUINO_2026-08-11_08.47.31.msq").as_deref(),
            Some("2026-08-11T08:47:31Z")
        );
        // ...including project names that themselves contain underscores.
        assert_eq!(
            parse_restore_point_timestamp("My_Turbo_Build_2025-01-02_03.04.05.msq").as_deref(),
            Some("2025-01-02T03:04:05Z")
        );
        // A renamed / hand-made file has no parseable timestamp — and must NOT
        // be silently assigned one (previously it got Utc::now()).
        assert_eq!(
            parse_restore_point_timestamp("backup_before_turbo.msq"),
            None
        );
        // A garbage segment of the right length must be rejected, not accepted
        // as a pseudo-date.
        assert_eq!(
            parse_restore_point_timestamp("proj_xxxxxxxxxx_yy.zz.ww.msq"),
            None
        );
    }

    #[test]
    fn test_unparseable_restore_point_timestamp_is_stable() {
        // The old fallback returned `Utc::now()` on every listing, so an
        // unparseable file's "created" jittered forward each refresh and always
        // sorted as the newest point — surviving every prune while dated
        // backups were deleted. The mtime fallback must instead be stable
        // across calls (and a dated backup's parsed timestamp obviously is).
        let dir = temp_dir().join(format!("libretune_rp_ts_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let path = dir.join("backup_before_turbo.msq");
        fs::write(&path, b"<msq/>").unwrap();
        let md = fs::metadata(&path).unwrap();

        let a = restore_point_created("backup_before_turbo.msq", &md);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let b = restore_point_created("backup_before_turbo.msq", &md);
        assert_eq!(a, b, "unparseable restore-point timestamp must be stable");

        // A dated point ranks above it, and its value is the embedded date, not
        // a filesystem time — so real backups keep their true order.
        let dated = restore_point_created("Proj_2026-08-09_10.00.00.msq", &md);
        assert_eq!(dated, "2026-08-09T10:00:00Z");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_project_creation() {
        let temp = temp_dir().join("libretune_test_projects");
        let _ = fs::remove_dir_all(&temp);

        // Create a fake INI file
        let ini_path = temp.join("test.ini");
        fs::create_dir_all(&temp).unwrap();
        fs::write(&ini_path, "[MegaTune]\nsignature = \"TestECU 1.0\"").unwrap();

        // Create project
        let project =
            Project::create("Test Project", &ini_path, "TestECU 1.0", Some(&temp)).unwrap();

        assert_eq!(project.config.name, "Test Project");
        assert_eq!(project.config.signature, "TestECU 1.0");
        assert!(project.path.join("project.json").exists());
        assert!(project.path.join("projectCfg/definition.ini").exists());

        // Cleanup
        let _ = fs::remove_dir_all(&temp);
    }

    /// The `ecuSettings` of a real Speeduino 202103 TS project. Import used to
    /// drop it, so the opened project fell back to the units preference and
    /// lost `resetcontrol_adv` / `enablehardware_test`.
    #[test]
    fn import_keeps_the_projects_ini_settings() {
        let temp = temp_dir().join(format!("libretune_ts_import_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let ts = temp.join("MX5");
        fs::create_dir_all(ts.join("projectCfg")).unwrap();
        fs::write(
            ts.join("projectCfg/mainController.ini"),
            "[MegaTune]\nsignature = \"speeduino 202103\"\n",
        )
        .unwrap();
        fs::write(
            ts.join("projectCfg/project.properties"),
            "projectName=MX5\n\
             ecuConfigFile=mainController.ini\n\
             veTableDialogVE\\ Table_width=1026\n\
             ecuSettings=AFR|CAN_COMMANDS|CELSIUS|enablehardware_test|resetcontrol_adv|\n",
        )
        .unwrap();
        let target = temp.join("projects");
        fs::create_dir_all(&target).unwrap();

        let project = Project::import_tunerstudio(&ts, Some(&target)).unwrap();

        let props_path = project
            .ini_path()
            .parent()
            .unwrap()
            .join("project.properties");
        let props = Properties::load(&props_path).unwrap();
        assert_eq!(
            props.get("ecuSettings").map(String::as_str),
            Some("AFR|CAN_COMMANDS|CELSIUS|enablehardware_test|resetcontrol_adv|")
        );
        assert!(
            props.get("veTableDialogVE Table_width").is_none(),
            "only the INI settings are carried, not TS's window layout"
        );

        let _ = fs::remove_dir_all(&temp);
    }

    /// A project with a tune in it, in `dir`.
    fn project_with_a_tune(dir: &Path) -> Project {
        let ini = dir.join("test.ini");
        fs::write(&ini, "[MegaTune]\nsignature = \"TestECU 1.0\"").unwrap();
        let mut project = Project::create("Kept", &ini, "TestECU 1.0", Some(dir)).unwrap();
        let mut tune = TuneFile::new("TestECU 1.0");
        tune.set_constant("reqFuel", TuneValue::Scalar(12.0));
        project.current_tune = Some(tune);
        project.save_current_tune().unwrap();
        project
    }

    #[test]
    fn a_project_with_a_cut_off_tune_is_refused_and_the_file_kept() {
        let dir = tempfile::tempdir().unwrap();
        let project = project_with_a_tune(dir.path());
        let file = project.current_tune_path();
        let whole = fs::read(&file).unwrap();
        let half = &whole[..whole.len() - 12];
        fs::write(&file, half).unwrap();

        let e = Project::open(&project.path).unwrap_err().to_string();
        assert!(e.contains("the end of the file is missing"), "{e}");
        assert!(e.contains("without a tune"), "{e}");

        let point = project.create_restore_point().unwrap();
        let e = Project::open(&project.path).unwrap_err().to_string();
        let name = point.file_name().unwrap().to_string_lossy().into_owned();
        assert!(e.contains(&name), "{e}");

        assert_eq!(fs::read(&file).unwrap(), half, "the file is left as it was");
        // Following the message opens the project again.
        fs::copy(&point, &file).unwrap();
        let open = Project::open(&project.path).unwrap();
        assert!(matches!(
            open.current_tune.unwrap().get_constant("reqFuel"),
            Some(TuneValue::Scalar(v)) if *v == 12.0
        ));
        // As does moving the tune away.
        fs::remove_file(&file).unwrap();
        assert!(Project::open(&project.path).unwrap().current_tune.is_none());
    }

    #[test]
    fn unreadable_pc_variables_are_kept_beside_the_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        let project = project_with_a_tune(dir.path());
        let pc = project.pc_variables_path();
        fs::write(&pc, "<msq><page number=\"-1\"><constant name=\"a\">1").unwrap();

        let open = Project::open(&project.path).unwrap();
        assert!(open.current_tune.is_some());
        assert!(!pc.exists());
        let kept = fs::read_dir(pc.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .find(|n| n.starts_with("pcVariableValues.damaged-"));
        assert!(kept.is_some());
    }

    #[test]
    fn importing_a_damaged_tune_leaves_no_project_behind() {
        let dir = tempfile::tempdir().unwrap();
        let ts = dir.path().join("Bought");
        fs::create_dir_all(ts.join("projectCfg")).unwrap();
        fs::write(
            ts.join("projectCfg/mainController.ini"),
            "[MegaTune]\nsignature = \"TestECU 1.0\"\n",
        )
        .unwrap();
        fs::write(
            ts.join("projectCfg/project.properties"),
            "projectName=Bought\n",
        )
        .unwrap();
        fs::write(
            ts.join("CurrentTune.msq"),
            "<msq><versionInfo signature=\"TestECU 1.0\"/>",
        )
        .unwrap();
        let target = dir.path().join("projects");
        fs::create_dir_all(&target).unwrap();

        let e = Project::import_tunerstudio(&ts, Some(&target)).unwrap_err();
        assert!(e.to_string().contains("CurrentTune.msq"), "{e}");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[test]
    fn bare_filename_rule() {
        for good in ["a.msq", "Proj_2026-08-09_10.00.00.msq", "with space.msq"] {
            assert!(is_bare_filename(good), "{good:?} should be accepted");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden.msq",
            "a/b.msq",
            "a\\b.msq",
            "/abs.msq",
            "C:\\abs.msq",
        ] {
            assert!(!is_bare_filename(bad), "{bad:?} should be refused");
        }
    }

    /// The filename reaches us straight from the webview. Anything that is not
    /// a bare name inside `restorePoints/` must be refused before any file is
    /// touched, and a planted symlink must not let a well-formed name point
    /// elsewhere (#440).
    #[test]
    fn restore_point_name_is_confined_to_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project {
            path: dir.path().to_path_buf(),
            config: ProjectConfig::default(),
            current_tune: None,
            dirty: false,
        };
        let restore_dir = project.restore_points_dir();
        fs::create_dir_all(&restore_dir).unwrap();
        let real = restore_dir.join("Proj_2026-08-09_10.00.00.msq");
        fs::write(&real, b"<msq/>").unwrap();
        let victim = dir.path().join("CurrentTune.msq");
        fs::write(&victim, b"<msq/>").unwrap();
        let absolute = victim.to_str().unwrap().to_string();

        let escapes = [
            absolute.as_str(),
            "../CurrentTune.msq",
            "..\\CurrentTune.msq",
            "sub/x.msq",
            "..",
            ".",
            "",
        ];
        for name in escapes {
            let err = project.delete_restore_point(name).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name:?}");
            let err = project.load_restore_point(name).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name:?}");
        }
        assert!(victim.exists(), "nothing outside the directory was touched");
        assert!(real.exists(), "the real restore point was untouched");
        assert!(project.current_tune.is_none());

        // A name that is well-formed but absent is a plain NotFound.
        let err = project.delete_restore_point("no_such.msq").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);

        // A symlink with a legitimate-looking name that points outside the
        // directory is still refused.
        #[cfg(unix)]
        {
            let link = restore_dir.join("Proj_2026-08-10_00.00.00.msq");
            std::os::unix::fs::symlink(&victim, &link).unwrap();
            let err = project
                .delete_restore_point("Proj_2026-08-10_00.00.00.msq")
                .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            assert!(victim.exists(), "symlink target must survive");
        }

        // A genuine name deletes exactly that file.
        project
            .delete_restore_point("Proj_2026-08-09_10.00.00.msq")
            .unwrap();
        assert!(!real.exists());
        assert!(victim.exists());
    }
}
