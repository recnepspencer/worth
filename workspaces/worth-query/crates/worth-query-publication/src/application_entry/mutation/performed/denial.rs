/// Why a mutation with required program outputs was refused before its commit.
#[derive(Debug)]
pub enum WorthQueryPerformedMutationExecutionDenial {
    Action(worth_query_installation::facade::WorthQueryActionResolutionDenial),
    ForeignProgram,
    UndeclaredOutputRoot,
    Connection(
        worth_query_execution::facade::primary_graph::WorthQueryRequiredOutputConnectionDenial,
    ),
    Mutation(crate::application_entry::WorthQueryApplicationRequestMutationDenial),
}

/// Why a landed mutation's required outputs could not start. `recovery_posture` says
/// whether a fresh request can retry.
#[derive(Debug)]
pub enum WorthQueryRequiredOutputPreparationDenial {
    ForeignProgram,
    UndeclaredOutputRoot,
    MissingPerformedDelivery,
    MissingSource,
    /// Complete original discovery could not be retained or combined.
    Dependencies(worth_query_execution::publication_boundary::discovery_currentness::WorthQueryRequiredSetCurrentnessDenial),
    SourceQuery(crate::application_entry::WorthQueryApplicationRequestQueryDenial),
    ReadObservation(
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    ),
    DemandExecution(worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenial),
    Demand(crate::application_entry::WorthQueryApplicationOutputDemandDenial),
    Connection(
        worth_query_execution::facade::primary_graph::WorthQueryRequiredOutputConnectionDenial,
    ),
    Closed,
}

mod recovery_posture;
pub use recovery_posture::WorthQueryRequiredOutputRecoveryPosture;

impl From<worth_query_execution::facade::primary_graph::WorthQuerySourceExpectationDenial>
    for WorthQueryRequiredOutputPreparationDenial
{
    fn from(
        cause: worth_query_execution::facade::primary_graph::WorthQuerySourceExpectationDenial,
    ) -> Self {
        Self::Dependencies(
            worth_query_execution::publication_boundary::discovery_currentness::WorthQueryRequiredSetCurrentnessDenial::Source(cause),
        )
    }
}

impl From<worth_query_execution::publication_boundary::discovery_currentness::WorthQueryRequiredSetCurrentnessDenial>
    for WorthQueryRequiredOutputPreparationDenial
{
    fn from(cause: worth_query_execution::publication_boundary::discovery_currentness::WorthQueryRequiredSetCurrentnessDenial) -> Self {
        use worth_query_execution::publication_boundary::discovery_currentness::WorthQueryRequiredSetCurrentnessDenial;
        match cause {
            WorthQueryRequiredSetCurrentnessDenial::Source(cause) => Self::from(cause),
            WorthQueryRequiredSetCurrentnessDenial::Output(cause) => {
                Self::Dependencies(WorthQueryRequiredSetCurrentnessDenial::Output(cause))
            }
        }
    }
}

impl WorthQueryRequiredOutputPreparationDenial {
    pub(in crate::application_entry) fn advancement(
        cause: worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ) -> Self {
        Self::Demand(
            crate::application_entry::WorthQueryApplicationOutputDemandDenial::advancement(cause),
        )
    }
}

impl WorthQueryRequiredOutputPreparationDenial {
    fn native_demand_mut(
        &mut self,
    ) -> Option<&mut worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenial>
    {
        use crate::application_entry::WorthQueryApplicationOutputDemandDenial as Demand;
        match self {
            Self::DemandExecution(cause) | Self::Demand(Demand::Demand(cause)) => Some(cause),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn take_managed_cleanup(
        &mut self,
    ) -> Option<
        Box<worth_query_execution::facade::primary_graph::WorthQueryApplicationCleanupRequired>,
    > {
        self.native_demand_mut()
            .and_then(|cause| cause.take_managed_cleanup())
    }

    pub(in crate::application_entry) fn take_read_cleanup(
        &mut self,
    ) -> Option<worth_query_execution::facade::primary_graph::WorthQueryOutputReadCleanup> {
        self.native_demand_mut()
            .and_then(|cause| cause.take_read_cleanup())
    }
}
#[cfg(test)]
#[path = "denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryRequiredOutputPreparationDenial, "query.request.output_preparation", "A required application output could not be prepared.",
    match {
        Self::SourceQuery(cause) => (from cause),
        Self::ReadObservation(cause) => (from cause),
        Self::DemandExecution(cause) => (from cause),
        Self::Demand(cause) => (from cause),
        Self::ForeignProgram => (Authorization),
        Self::UndeclaredOutputRoot | Self::MissingPerformedDelivery | Self::MissingSource | Self::Closed => (NotFound),
        Self::Dependencies(_) => (Conflict),
        Self::Connection(_) => (InvalidInput),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryPerformedMutationExecutionDenial, "query.request.performed_mutation", "The performed mutation could not be prepared.",
    match {
        Self::Mutation(cause) => (from cause),
        Self::ForeignProgram => (Authorization),
        Self::UndeclaredOutputRoot => (NotFound),
        Self::Connection(_) => (InvalidInput),
        Self::Action(_) => (Defect),
    }
);
