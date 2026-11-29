use crate::adapter::{TruthWritebackAuthority, TruthWritebackRequest};
use crate::facade::BridgeWritebackError;
use crate::facade::BridgeWritebackOutcomeClass;

#[derive(Clone)]
pub(in crate::facade::tests) struct StaticWritebackAuthority;

impl TruthWritebackAuthority for StaticWritebackAuthority {
    fn execute_writeback(
        &self,
        request: TruthWritebackRequest,
    ) -> Result<crate::adapter::TruthWritebackReceipt, BridgeWritebackError> {
        Ok(crate::adapter::TruthWritebackReceipt::new(
            BridgeWritebackOutcomeClass::AuthoritativeCommit,
            &request,
        ))
    }
}
