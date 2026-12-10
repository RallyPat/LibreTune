//! Dyno (chassis dynamometer) runs: loading, header detection, comparison.

use crate::{Backend, BackendResult};
use libretune_core::datalog::dyno::{detect_csv_headers, DynoComparison, DynoRun};

impl Backend {
    /// Load a dyno CSV file and return the parsed run data
    pub async fn load_dyno_run(&self, path: String, name: String) -> BackendResult<DynoRun> {
        Ok(
            DynoRun::from_csv(&path, name)
                .map_err(|e| format!("Failed to load dyno CSV: {}", e))?,
        )
    }

    /// Detect CSV column headers for dyno import
    pub async fn detect_dyno_headers(&self, path: String) -> BackendResult<Vec<String>> {
        Ok(detect_csv_headers(&path).map_err(|e| format!("Failed to read CSV headers: {}", e))?)
    }

    /// Compare two dyno runs
    pub async fn compare_dyno_runs(
        &self,
        run_a: DynoRun,
        run_b: DynoRun,
    ) -> BackendResult<DynoComparison> {
        Ok(DynoComparison::compare(run_a, run_b))
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;

    #[tokio::test]
    async fn two_runs_are_loaded_and_compared() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, power: f64| {
            let path = dir.path().join(name);
            let mut csv = String::from("RPM,HP,Torque\n");
            for rpm in (2000..=6000).step_by(1000) {
                csv += &format!("{rpm},{},{}\n", power * rpm as f64 / 1000.0, 150.0);
            }
            std::fs::write(&path, csv).unwrap();
            path.to_string_lossy().into_owned()
        };
        let before = write("before.csv", 20.0);
        let after = write("after.csv", 22.0);
        let session = Backend::for_test();

        assert_eq!(
            session.detect_dyno_headers(before.clone()).await.unwrap(),
            ["RPM", "HP", "Torque"]
        );
        let a = session
            .load_dyno_run(before, "Before".into())
            .await
            .unwrap();
        let b = session.load_dyno_run(after, "After".into()).await.unwrap();
        assert_eq!(a.name, "Before");
        assert_eq!(a.data.len(), 5);

        let comparison = session.compare_dyno_runs(a, b).await.unwrap();
        assert_eq!(comparison.hp_diff.len(), 5);
        assert!((comparison.hp_diff[4].1 - 12.0).abs() < 1e-9);
        assert!(comparison.torque_diff.iter().all(|(_, d)| *d == 0.0));

        let missing = dir.path().join("missing.csv");
        let missing = missing.to_string_lossy().into_owned();
        let err = session
            .load_dyno_run(missing.clone(), "x".into())
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to load dyno CSV"),
            "{err}"
        );
        let err = session.detect_dyno_headers(missing).await.unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to read CSV headers"),
            "{err}"
        );
    }
}
