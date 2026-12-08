//! Prefer the exact issued receipt after canonical replay has admitted it.
use super::WorthQueryHostSession;
use crate::session::{WorthQuerySessionCommit, WorthQuerySessionRunDenial};
use worth_query_declaration::facade::application_schema::ApplicationSchema;

impl<S: ApplicationSchema, P> WorthQueryHostSession<'_, S, P> {
    pub(in crate::session) fn settle_keyed_blob_receipt<D, R>(
        &self,
        result: Result<WorthQuerySessionCommit<R>, WorthQuerySessionRunDenial<D>>,
    ) -> Result<WorthQuerySessionCommit<R>, WorthQuerySessionRunDenial<D>> {
        let graph = self.home.graph_runtime();
        match result {
            Ok(committed) => {
                graph.remember_blob_receipt(committed.receipt());
                Ok(committed)
            }
            Err(WorthQuerySessionRunDenial::RecoveredCommitted(recovered)) => {
                Err(match graph.replay_blob_receipt(&recovered) {
                    Some(receipt) => {
                        WorthQuerySessionRunDenial::AlreadyCommitted(Box::new(receipt))
                    }
                    None => WorthQuerySessionRunDenial::RecoveredCommitted(recovered),
                })
            }
            other => other,
        }
    }
}
