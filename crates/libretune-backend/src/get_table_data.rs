//! get_table_data command (extracted from lib.rs).

use crate::table_internals::{get_table_data_internal, TableData};
use crate::{Backend, BackendResult};

impl Backend {
    pub async fn get_table_data(&self, table_name: String) -> BackendResult<TableData> {
        Ok(get_table_data_internal(self, &table_name).await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::table_internals::table_tests::{table_image, table_session};
    use crate::test_fixtures::INI_SYMBOLS;

    #[tokio::test]
    async fn the_command_returns_the_table_and_names_a_missing_one() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = table_session(table_image()).await;

        let table = session.get_table_data("veMap".into()).await.unwrap();
        assert_eq!(table.name, "veTbl");
        assert_eq!(table.z_values.len(), 3);
        // Units, decimals and range come from the INI constants.
        assert_eq!(
            (table.z_format.units.as_str(), table.z_format.digits),
            ("%", 1)
        );
        assert_eq!((table.z_format.min, table.z_format.max), (0.0, 127.5));
        assert_eq!(table.x_format.units, "rpm");
        assert_eq!(table.y_format.units, "kPa");
        let err = session
            .get_table_data("nope".into())
            .await
            .err()
            .expect("must fail");
        assert!(err.to_string().contains("nope"), "{err}");
    }
}
