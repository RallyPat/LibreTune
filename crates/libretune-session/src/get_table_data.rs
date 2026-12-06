//! get_table_data command (extracted from lib.rs).

use crate::table_internals::{get_table_data_internal, TableData};
use crate::{Session, SessionResult};

impl Session {
    pub async fn get_table_data(&self, table_name: String) -> SessionResult<TableData> {
        Ok(get_table_data_internal(self, &table_name).await?)
    }
}
