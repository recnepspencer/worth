//! A read-only operation envelope never receives an admission or a mutation root.
use super::*;
impl<'runtime, S: ApplicationSchema> WorthQueryApplicationInvariantProjectionReader<'runtime, S> {
    /// The one envelope every inspection reads through, over this reader's own
    /// snapshot, work and realized scope.
    pub(crate) fn inspect<O, T>(
        &mut self,
        contracts: Option<Arc<WorthQueryCompiledApplicationOperationContracts>>,
        product: Option<&crate::basis::WorthQueryProductBranchLease>,
        projection: impl FnOnce(
            &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, 'runtime, S, O, false>,
        ) -> T,
    ) -> (T, DecisionReads) {
        let mut decision_facts = DecisionReads::default();
        let mut operation_reader = WorthQueryApplicationOperationInvariantProjectionReader {
            source_query: None,
            source_context_use: None,
            admitted_contracts: contracts,
            runtime_authority: self.runtime_authority,
            binding_identity: self.binding_identity,
            reader: self,
            admission_identity: None,
            opaque_read_only: true,
            selected_product: product,
            admitted_root: None,
            admitted_principal: None,
            query_context: None,
            operation_scope: None,
            decision_facts: &mut decision_facts,
            _operation: PhantomData,
            request_local: PhantomData,
        };
        let output = projection(&mut operation_reader);
        (output, decision_facts)
    }
}
