//! Typed owner evidence carried without changing the denial category.

#[derive(Debug)]
pub enum DenialCause {
    CoupledProducer(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial),
    DomainValue(worth_query_installation::facade::ApplicationValueDecodeDenial),
    DomainValueAdmission(crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial),
    UnobservedWrite(worth_query_execution_contracts::facade::WorthQueryApplicationUnobservedWrite),
    SigningLifecycleAttempt(
        worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
    ),
    SourceRebase(crate::domain_computation::primary_graph::application_attempt::fact::postcommit_currentness::PreparedRebaseDenial),
    InvariantExecution(crate::domain_computation::WorthQueryInvariantExecutionFailure),
    /// The operation's declared output names were refused against the
    /// commit basis before the transaction was staged.
    PersistentNameOutput(
        worth_query_execution_foundation::facade::installed_naming::WorthQueryOutputNameDenial,
    ),
    ProviderSession(crate::domain_computation::WorthQueryProviderSessionFailure),
    /// The entity type, unique field and key a refused unique write names.
    KeyedEntity(crate::domain_computation::primary_graph::WorthQueryKeyedEntityRefusal),
    DecisionReadSet(crate::domain_computation::WorthQueryDecisionReadSetFailure),
    /// The request's own authorization stopped the commit: its security
    /// basis on the branch, or what it may do there.
    RequestAuthority(
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind,
    ),
    Execution(
        Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    ),
}
