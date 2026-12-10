//! Tune annotations: notes on constants, tables and cells.
//!
//! Annotations are user-authored notes attached to constants, tables, or
//! individual cells. Persisted in the .msq file alongside tune data.

use crate::{Backend, BackendResult};
use libretune_core::tune::{AnnotationTag, TuneAnnotation};

impl Backend {
    /// Set an annotation on a constant, table, or cell.
    /// Key format: `"constant_name"` for scalars, `"table_name:row:col"` for cells.
    pub async fn set_annotation(
        &self,
        key: String,
        text: String,
        tag: Option<String>,
    ) -> BackendResult<()> {
        let annotation_tag = tag.and_then(|t| match t.as_str() {
            "info" => Some(AnnotationTag::Info),
            "warning" => Some(AnnotationTag::Warning),
            "critical" => Some(AnnotationTag::Critical),
            "success" => Some(AnnotationTag::Success),
            "todo" => Some(AnnotationTag::Todo),
            _ => None,
        });

        let annotation = TuneAnnotation {
            text,
            author: None,
            created: chrono::Utc::now().to_rfc3339(),
            modified: None,
            tag: annotation_tag,
        };

        let mut tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_mut().ok_or("No tune loaded")?;
        tune.set_annotation(key, annotation);

        Ok(())
    }

    pub async fn get_annotation(&self, key: String) -> BackendResult<Option<TuneAnnotation>> {
        let tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_ref().ok_or("No tune loaded")?;
        Ok(tune.get_annotation(&key).cloned())
    }

    pub async fn get_table_annotations(
        &self,
        table_name: String,
    ) -> BackendResult<Vec<(String, TuneAnnotation)>> {
        let tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_ref().ok_or("No tune loaded")?;
        let annotations = tune
            .get_table_annotations(&table_name)
            .into_iter()
            .map(|(k, a)| (k.clone(), a.clone()))
            .collect();
        Ok(annotations)
    }

    pub async fn delete_annotation(&self, key: String) -> BackendResult<bool> {
        let mut tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_mut().ok_or("No tune loaded")?;
        Ok(tune.delete_annotation(&key))
    }

    pub async fn get_all_annotations(
        &self,
    ) -> BackendResult<std::collections::HashMap<String, TuneAnnotation>> {
        let tune_guard = self.current_tune.lock().await;
        let tune = tune_guard.as_ref().ok_or("No tune loaded")?;
        Ok(tune.all_annotations().clone())
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;
    use libretune_core::tune::{AnnotationTag, TuneFile};

    #[tokio::test]
    async fn notes_are_kept_on_the_tune_by_key() {
        let session = Backend::for_test();
        *session.current_tune.lock().await = Some(TuneFile::new("test 1"));

        for (key, tag) in [
            ("reqFuel", Some("info")),
            ("veTable1Tbl", Some("warning")),
            ("veTable1Tbl:2:3", Some("critical")),
            ("veTable1Tbl:0:0", Some("success")),
            ("veTable10Tbl", Some("todo")),
            ("ignTable", Some("shouting")),
        ] {
            session
                .set_annotation(key.into(), format!("note on {key}"), tag.map(Into::into))
                .await
                .unwrap();
        }

        let note = session
            .get_annotation("veTable1Tbl:2:3".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(note.text, "note on veTable1Tbl:2:3");
        assert_eq!(note.tag, Some(AnnotationTag::Critical));
        assert!(chrono::DateTime::parse_from_rfc3339(&note.created).is_ok());
        let tag = |key: &str| {
            let session = &session;
            let key = key.to_string();
            async move { session.get_annotation(key).await.unwrap().unwrap().tag }
        };
        assert_eq!(tag("reqFuel").await, Some(AnnotationTag::Info));
        assert_eq!(tag("veTable1Tbl").await, Some(AnnotationTag::Warning));
        assert_eq!(tag("veTable1Tbl:0:0").await, Some(AnnotationTag::Success));
        assert_eq!(tag("veTable10Tbl").await, Some(AnnotationTag::Todo));
        assert_eq!(tag("ignTable").await, None, "an unknown tag is dropped");

        // The table's own note and its cells, not a table whose name starts
        // the same way.
        let mut keys: Vec<_> = session
            .get_table_annotations("veTable1Tbl".into())
            .await
            .unwrap()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        keys.sort();
        assert_eq!(keys, ["veTable1Tbl", "veTable1Tbl:0:0", "veTable1Tbl:2:3"]);

        assert!(session.delete_annotation("reqFuel".into()).await.unwrap());
        assert!(!session.delete_annotation("reqFuel".into()).await.unwrap());
        assert!(session
            .get_annotation("reqFuel".into())
            .await
            .unwrap()
            .is_none());
        assert_eq!(session.get_all_annotations().await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn notes_need_a_tune() {
        let session = Backend::for_test();
        let errors = [
            session
                .set_annotation("k".into(), "t".into(), None)
                .await
                .unwrap_err(),
            session.get_annotation("k".into()).await.unwrap_err(),
            session.get_table_annotations("k".into()).await.unwrap_err(),
            session.delete_annotation("k".into()).await.unwrap_err(),
            session.get_all_annotations().await.unwrap_err(),
        ];
        for err in errors {
            assert_eq!(err.to_string(), "No tune loaded");
        }
    }
}
