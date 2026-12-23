//! Dashboard files: load, save, create, rename, duplicate, delete, validate,
//! and their gauges' ranges brought in line with the INI.

use crate::dash_layout::generate_unique_filename;
use crate::ini_meta::GaugeInfo;
use crate::{Backend, BackendResult};
use libretune_core::dash::{
    self, create_basic_dashboard, create_telemetry_live_dashboard, create_tuning_dashboard,
    DashComponent, DashFile, VersionInfo,
};
use libretune_core::ini::EcuDefinition;
use std::path::{Path, PathBuf};

/// Each gauge's title, units, range, limits and digits from the INI's
/// `[GaugeConfigurations]` entry for its channel (else its title, matched
/// ignoring case). A range the INI can't give (an unresolved expression,
/// or high not above low) and limits it leaves unset keep the file's.
/// Returns how many gauges changed.
pub fn apply_gauge_infos(file: &mut DashFile, gauges: &[GaugeInfo]) -> usize {
    let find = |key: &str, by: fn(&GaugeInfo) -> &str| {
        (!key.trim().is_empty())
            .then(|| {
                gauges
                    .iter()
                    .find(|g| by(g).eq_ignore_ascii_case(key.trim()))
            })
            .flatten()
    };
    let mut changed = 0;
    for cluster in file.clusters_mut() {
        for comp in &mut cluster.components {
            let DashComponent::Gauge(g) = comp else {
                continue;
            };
            let Some(info) =
                find(&g.output_channel, |i| &i.channel).or_else(|| find(&g.title, |i| &i.name))
            else {
                continue;
            };
            let before = (
                g.title.clone(),
                g.units.clone(),
                g.min,
                g.max,
                g.low_warning,
                g.high_warning,
                g.low_critical,
                g.high_critical,
                g.value_digits,
            );
            if !info.title.trim().is_empty() {
                g.title = info.title.clone();
            }
            g.units = info.units.clone();
            if info.lo.is_finite() && info.hi.is_finite() && info.hi > info.lo {
                g.min = info.lo;
                g.max = info.hi;
            }
            let limit = |v: f64, was: Option<f64>| if v.is_finite() { Some(v) } else { was };
            g.low_warning = limit(info.low_warning, g.low_warning);
            g.high_warning = limit(info.high_warning, g.high_warning);
            g.low_critical = limit(info.low_danger, g.low_critical);
            g.high_critical = limit(info.high_danger, g.high_critical);
            g.value_digits = info.digits as i32;
            let after = (
                g.title.clone(),
                g.units.clone(),
                g.min,
                g.max,
                g.low_warning,
                g.high_warning,
                g.low_critical,
                g.high_critical,
                g.value_digits,
            );
            if before != after {
                changed += 1;
            }
        }
    }
    changed
}

impl Backend {
    /// A dashboard with its gauges' ranges from the loaded INI (see
    /// [`apply_gauge_infos`]), and how many changed.
    pub async fn sync_dash_ranges(&self, mut file: DashFile) -> BackendResult<(DashFile, usize)> {
        let gauges = self.get_gauge_configs().await?;
        let changed = apply_gauge_infos(&mut file, &gauges);
        Ok((file, changed))
    }
}

impl Backend {
    /// Load a TS .dash file and return the full DashFile structure
    pub async fn get_dash_file(&self, path: String) -> BackendResult<DashFile> {
        println!("[get_dash_file] Loading from: {}", path);

        let lower = path.to_lowercase();

        let dash_file = if lower.ends_with(".gauge") {
            let gauge_file = dash::load_gauge_file(Path::new(&path))
                .map_err(|e| format!("Failed to parse gauge XML: {}", e))?;

            let mut dash_file = DashFile {
                bibliography: gauge_file.bibliography,
                version_info: gauge_file.version_info,
                ..Default::default()
            };
            dash_file.gauge_cluster.embedded_images = gauge_file.embedded_images;
            dash_file
                .gauge_cluster
                .components
                .push(DashComponent::Gauge(Box::new(gauge_file.gauge)));
            dash_file
        } else {
            let content = std::fs::read_to_string(&path)
                .map_err(|e| format!("Failed to read dashboard file: {}", e))?;

            dash::parse_dash_file(&content)
                .map_err(|e| format!("Failed to parse dashboard XML: {}", e))?
        };

        println!(
            "[get_dash_file] Loaded {} components, {} embedded images",
            dash_file.gauge_cluster.components.len(),
            dash_file.gauge_cluster.embedded_images.len()
        );
        Ok(dash_file)
    }

    /// Validate a dashboard file and return a detailed report
    pub async fn validate_dashboard(
        &self,
        dash_file: DashFile,
        project_name: Option<String>,
    ) -> BackendResult<dash::ValidationReport> {
        println!("[validate_dashboard] Validating dashboard");

        // Load ECU definition if project name is provided
        let ecu_def = if let Some(ref proj_name) = project_name {
            // A project keeps its copy of the INI under projectCfg/.
            let ini_path = self
                .projects_dir()
                .join(proj_name)
                .join("projectCfg")
                .join("definition.ini");

            if ini_path.exists() {
                match EcuDefinition::from_file(ini_path.to_string_lossy().as_ref()) {
                    Ok(def) => Some(def),
                    Err(e) => {
                        println!(
                            "[validate_dashboard] Warning: Could not load INI for validation: {}",
                            e
                        );
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let report = dash::validate_dashboard(&dash_file, ecu_def.as_ref());

        println!(
            "[validate_dashboard] Validation complete: {} errors, {} warnings",
            report.errors.len(),
            report.warnings.len()
        );

        Ok(report)
    }

    /// Save a TS .dash or .gauge file directly to a path
    pub async fn save_dash_file(&self, path: String, dash_file: DashFile) -> BackendResult<()> {
        let lower = path.to_lowercase();
        let path_buf = PathBuf::from(&path);

        if lower.ends_with(".gauge") {
            let gauge = dash_file
                .gauge_cluster
                .components
                .iter()
                .find_map(|comp| match comp {
                    DashComponent::Gauge(g) => Some((**g).clone()),
                    _ => None,
                })
                .ok_or_else(|| "Gauge file must contain a gauge component".to_string())?;

            let gauge_file = dash::GaugeFile {
                bibliography: dash_file.bibliography.clone(),
                version_info: VersionInfo {
                    file_format: "1.0".to_string(),
                    firmware_signature: dash_file.version_info.firmware_signature.clone(),
                },
                embedded_images: dash_file.gauge_cluster.embedded_images.clone(),
                gauge,
            };

            dash::save_gauge_file(&gauge_file, &path_buf)
                .map_err(|e| format!("Failed to write gauge file: {}", e))?;
        } else {
            dash::save_dash_file(&dash_file, &path_buf)
                .map_err(|e| format!("Failed to write dashboard file: {}", e))?;
        }

        Ok(())
    }

    /// Create a new dashboard file from a template in the user dashboards directory.
    pub async fn create_new_dashboard(
        &self,
        name: String,
        template: String,
    ) -> BackendResult<String> {
        let dash_dir = self.dashboards_dir();
        if !dash_dir.exists() {
            std::fs::create_dir_all(&dash_dir)
                .map_err(|e| format!("Failed to create dashboards directory: {}", e))?;
        }

        let mut file_name = name.trim().to_string();
        if file_name.is_empty() {
            file_name = "Dashboard".to_string();
        }
        if !file_name.to_lowercase().ends_with(".ltdash.xml") {
            file_name = format!("{}.ltdash.xml", file_name);
        }

        let target_name = if dash_dir.join(&file_name).exists() {
            generate_unique_filename(&dash_dir, &file_name)
        } else {
            file_name
        };

        let dash_file = match template.as_str() {
            "basic" => create_basic_dashboard(),
            "tuning" => create_tuning_dashboard(),
            "telemetry_live" | "f1_telemetry" => create_telemetry_live_dashboard(),
            _ => create_basic_dashboard(),
        };

        let target_path = dash_dir.join(&target_name);
        dash::save_dash_file(&dash_file, &target_path)
            .map_err(|e| format!("Failed to write dashboard file: {}", e))?;

        Ok(target_path.to_string_lossy().to_string())
    }

    /// Rename an existing dashboard file.
    pub async fn rename_dashboard(&self, path: String, new_name: String) -> BackendResult<String> {
        let source = PathBuf::from(&path);
        let parent = source
            .parent()
            .ok_or_else(|| "Invalid dashboard path".to_string())?
            .to_path_buf();

        let ext = if path.to_lowercase().ends_with(".ltdash.xml") {
            ".ltdash.xml"
        } else if path.to_lowercase().ends_with(".dash") {
            ".dash"
        } else if path.to_lowercase().ends_with(".gauge") {
            ".gauge"
        } else {
            ""
        };

        let mut file_name = new_name.trim().to_string();
        if file_name.is_empty() {
            file_name = "Dashboard".to_string();
        }
        if !ext.is_empty() && !file_name.to_lowercase().ends_with(ext) {
            file_name = format!("{}{}", file_name, ext);
        }

        let target_name = if parent.join(&file_name).exists() {
            generate_unique_filename(&parent, &file_name)
        } else {
            file_name
        };

        let target_path = parent.join(&target_name);
        std::fs::rename(&source, &target_path)
            .map_err(|e| format!("Failed to rename dashboard: {}", e))?;

        Ok(target_path.to_string_lossy().to_string())
    }

    /// Duplicate a dashboard file.
    pub async fn duplicate_dashboard(
        &self,
        path: String,
        new_name: String,
    ) -> BackendResult<String> {
        let source = PathBuf::from(&path);
        let parent = source
            .parent()
            .ok_or_else(|| "Invalid dashboard path".to_string())?
            .to_path_buf();

        let ext = if path.to_lowercase().ends_with(".ltdash.xml") {
            ".ltdash.xml"
        } else if path.to_lowercase().ends_with(".dash") {
            ".dash"
        } else if path.to_lowercase().ends_with(".gauge") {
            ".gauge"
        } else {
            ""
        };

        let mut file_name = new_name.trim().to_string();
        if file_name.is_empty() {
            file_name = "Dashboard Copy".to_string();
        }
        if !ext.is_empty() && !file_name.to_lowercase().ends_with(ext) {
            file_name = format!("{}{}", file_name, ext);
        }

        let target_name = if parent.join(&file_name).exists() {
            generate_unique_filename(&parent, &file_name)
        } else {
            file_name
        };

        let target_path = parent.join(&target_name);
        std::fs::copy(&source, &target_path)
            .map_err(|e| format!("Failed to duplicate dashboard: {}", e))?;

        Ok(target_path.to_string_lossy().to_string())
    }

    /// Export a dashboard to a specific path.
    pub async fn export_dashboard(&self, path: String, dash_file: DashFile) -> BackendResult<()> {
        self.save_dash_file(path, dash_file).await
    }

    /// Delete a dashboard file.
    pub async fn delete_dashboard(&self, path: String) -> BackendResult<()> {
        let path_buf = PathBuf::from(&path);
        if !path_buf.exists() {
            return Err("Dashboard file not found".to_string().into());
        }
        std::fs::remove_file(&path_buf)
            .map_err(|e| format!("Failed to delete dashboard: {}", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{DIALOG_INI, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::dash::{
        self, create_basic_dashboard, DashComponent, DashFile, ValidationError,
    };
    use std::path::Path;

    fn gauge_count(dash: &DashFile) -> usize {
        dash.gauge_cluster
            .components
            .iter()
            .filter(|c| matches!(c, DashComponent::Gauge(_)))
            .count()
    }

    fn path(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn a_dashboard_or_a_single_gauge_is_saved_and_read_back() {
        let session = Backend::for_test();
        let dir = tempfile::tempdir().unwrap();
        let basic = create_basic_dashboard();

        let dash_path = path(&dir.path().join("Mine.ltdash.xml"));
        session
            .save_dash_file(dash_path.clone(), basic.clone())
            .await
            .unwrap();
        let loaded = session.get_dash_file(dash_path).await.unwrap();
        assert_eq!(
            loaded.gauge_cluster.components.len(),
            basic.gauge_cluster.components.len()
        );

        // A .gauge file holds the dashboard's first gauge only.
        let gauge_path = path(&dir.path().join("Tach.GAUGE"));
        session
            .export_dashboard(gauge_path.clone(), basic.clone())
            .await
            .unwrap();
        let gauge = session.get_dash_file(gauge_path.clone()).await.unwrap();
        assert_eq!(gauge.gauge_cluster.components.len(), 1);
        assert_eq!(gauge_count(&gauge), 1);

        let err = session
            .save_dash_file(gauge_path, DashFile::default())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Gauge file must contain a gauge component");

        let not_xml = dir.path().join("broken.ltdash.xml");
        std::fs::write(&not_xml, "<<<").unwrap();
        let err = session.get_dash_file(path(&not_xml)).await.unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to parse dashboard XML"),
            "{err}"
        );
        let err = session
            .get_dash_file(path(&dir.path().join("missing.dash")))
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to read dashboard file"),
            "{err}"
        );
        let err = session
            .get_dash_file(path(&dir.path().join("missing.gauge")))
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to parse gauge XML"),
            "{err}"
        );
        let err = session
            .save_dash_file(path(&dir.path().join("no/such/dir.dash")), basic)
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Failed to write dashboard file"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn new_dashboards_come_from_a_template_under_a_free_name() {
        let session = Backend::for_test();
        let first = session
            .create_new_dashboard("Track".into(), "tuning".into())
            .await
            .unwrap();
        assert!(
            Path::new(&first).ends_with("dashboards/Track.ltdash.xml"),
            "{first}"
        );
        let second = session
            .create_new_dashboard("Track.ltdash.xml".into(), "telemetry_live".into())
            .await
            .unwrap();
        assert!(second.ends_with("Track_2.ltdash.xml"), "{second}");
        let unnamed = session
            .create_new_dashboard("   ".into(), "no such template".into())
            .await
            .unwrap();
        assert!(unnamed.ends_with("Dashboard.ltdash.xml"), "{unnamed}");

        let template = |p: &str| {
            let dash = dash::parse_dash_file(&std::fs::read_to_string(p).unwrap()).unwrap();
            dash.gauge_cluster.components.len()
        };
        assert_eq!(
            template(&unnamed),
            create_basic_dashboard().gauge_cluster.components.len(),
            "an unknown template falls back to Basic"
        );
        assert_ne!(template(&first), template(&second));
    }

    #[tokio::test]
    async fn dashboards_are_renamed_duplicated_and_deleted_beside_the_original() {
        let session = Backend::for_test();
        let original = session
            .create_new_dashboard("Street".into(), "basic".into())
            .await
            .unwrap();

        let copy = session
            .duplicate_dashboard(original.clone(), "".into())
            .await
            .unwrap();
        assert!(copy.ends_with("Dashboard Copy.ltdash.xml"), "{copy}");
        let copy2 = session
            .duplicate_dashboard(original.clone(), "Dashboard Copy".into())
            .await
            .unwrap();
        assert!(copy2.ends_with("Dashboard Copy_2.ltdash.xml"), "{copy2}");

        let renamed = session
            .rename_dashboard(copy, "Street".into())
            .await
            .unwrap();
        assert!(renamed.ends_with("Street_2.ltdash.xml"), "{renamed}");
        let renamed = session.rename_dashboard(renamed, " ".into()).await.unwrap();
        assert!(
            Path::new(&renamed).ends_with("Dashboard.ltdash.xml"),
            "{renamed}"
        );

        // Other extensions are kept too, and a file without one gets none.
        let dir = Path::new(&original).parent().unwrap();
        for (name, new_name, expect) in [
            ("old.dash", "legacy", "legacy.dash"),
            ("one.gauge", "tach", "tach.gauge"),
            ("notes", "notes2", "notes2"),
        ] {
            std::fs::write(dir.join(name), "x").unwrap();
            let dup = session
                .duplicate_dashboard(path(&dir.join(name)), format!("{new_name}-copy"))
                .await
                .unwrap();
            assert!(Path::new(&dup).exists());
            let moved = session
                .rename_dashboard(path(&dir.join(name)), new_name.into())
                .await
                .unwrap();
            assert!(moved.ends_with(expect), "{moved}");
        }

        session.delete_dashboard(renamed.clone()).await.unwrap();
        assert!(!Path::new(&renamed).exists());
        assert_eq!(
            session
                .delete_dashboard(renamed.clone())
                .await
                .unwrap_err()
                .to_string(),
            "Dashboard file not found"
        );
        let err = session
            .rename_dashboard(renamed.clone(), "x".into())
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to rename dashboard"),
            "{err}"
        );
        let err = session
            .duplicate_dashboard(renamed, "x".into())
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to duplicate dashboard"),
            "{err}"
        );
        for bad in ["", "/"] {
            assert_eq!(
                session
                    .rename_dashboard(bad.into(), "x".into())
                    .await
                    .unwrap_err()
                    .to_string(),
                "Invalid dashboard path"
            );
            assert_eq!(
                session
                    .duplicate_dashboard(bad.into(), "x".into())
                    .await
                    .unwrap_err()
                    .to_string(),
                "Invalid dashboard path"
            );
        }
    }

    #[tokio::test]
    async fn a_dashboard_is_checked_against_the_named_project_s_channels() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let basic = create_basic_dashboard();
        let unknown_channels = |report: &dash::ValidationReport| {
            report
                .errors
                .iter()
                .filter(|e| matches!(e, ValidationError::UnknownOutputChannel { .. }))
                .count()
        };

        let report = session
            .validate_dashboard(basic.clone(), None)
            .await
            .unwrap();
        assert_eq!(unknown_channels(&report), 0, "no INI, no channel checks");
        assert_eq!(report.stats.gauge_count, gauge_count(&basic));

        // A project name with no project behind it is the same as none.
        let report = session
            .validate_dashboard(basic.clone(), Some("Nowhere".into()))
            .await
            .unwrap();
        assert_eq!(unknown_channels(&report), 0);

        let cfg = session.projects_dir().join("Car").join("projectCfg");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("definition.ini"), DIALOG_INI).unwrap();
        let report = session
            .validate_dashboard(basic.clone(), Some("Car".into()))
            .await
            .unwrap();
        assert!(
            unknown_channels(&report) > 0,
            "Basic uses channels the fixture INI lacks: {:?}",
            report.errors
        );

        let report = session
            .validate_dashboard(DashFile::default(), None)
            .await
            .unwrap();
        assert!(report
            .errors
            .iter()
            .any(|e| matches!(e, ValidationError::EmptyDashboard)));
    }
}

#[cfg(test)]
mod range_tests {
    use super::apply_gauge_infos;
    use crate::ini_meta::GaugeInfo;
    use libretune_core::dash::{DashComponent, DashFile, GaugeConfig};

    fn info(channel: &str) -> GaugeInfo {
        GaugeInfo {
            name: format!("{channel}Gauge"),
            channel: channel.into(),
            title: "Coolant Temp".into(),
            units: "°C".into(),
            lo: -40.,
            hi: 120.,
            low_warning: f64::NAN,
            high_warning: 100.,
            low_danger: f64::NAN,
            high_danger: 110.,
            digits: 1,
        }
    }

    fn file(g: GaugeConfig) -> DashFile {
        let mut f = DashFile::default();
        f.gauge_cluster
            .components
            .push(DashComponent::Gauge(Box::new(g)));
        f
    }

    fn gauge(f: &DashFile) -> &GaugeConfig {
        match &f.gauge_cluster.components[0] {
            DashComponent::Gauge(g) => g,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_gauge_takes_the_ini_range_by_channel() {
        let mut f = file(GaugeConfig {
            output_channel: "CLT".into(),
            min: 0.,
            max: 200.,
            low_warning: Some(5.),
            ..GaugeConfig::default()
        });
        assert_eq!(apply_gauge_infos(&mut f, &[info("clt")]), 1);
        let g = gauge(&f);
        assert_eq!(
            (g.title.as_str(), g.units.as_str(), g.min, g.max),
            ("Coolant Temp", "°C", -40., 120.)
        );
        assert_eq!(
            (
                g.low_warning,
                g.high_warning,
                g.high_critical,
                g.value_digits
            ),
            (Some(5.), Some(100.), Some(110.), 1)
        );
        // Again: nothing to change.
        assert_eq!(apply_gauge_infos(&mut f, &[info("clt")]), 0);
    }

    #[test]
    fn an_unusable_ini_range_keeps_the_files() {
        let mut bad = info("rpm");
        bad.lo = 0.;
        bad.hi = f64::NAN;
        let mut f = file(GaugeConfig {
            output_channel: "rpm".into(),
            min: 0.,
            max: 8000.,
            ..GaugeConfig::default()
        });
        apply_gauge_infos(&mut f, &[bad]);
        assert_eq!(gauge(&f).max, 8000.);
        let mut f = file(GaugeConfig {
            output_channel: "unknown".into(),
            ..GaugeConfig::default()
        });
        assert_eq!(apply_gauge_infos(&mut f, &[info("rpm")]), 0);
    }
}
