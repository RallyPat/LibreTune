//! Find matching INIs command (trivial wrapper around lib helper).

use crate::signature::find_matching_inis_internal;
use crate::types::MatchingIniInfo;
use crate::{Backend, BackendResult};

impl Backend {
    pub async fn find_matching_inis(
        &self,
        ecu_signature: String,
    ) -> BackendResult<Vec<MatchingIniInfo>> {
        Ok(find_matching_inis_internal(self, &ecu_signature).await)
    }
}
