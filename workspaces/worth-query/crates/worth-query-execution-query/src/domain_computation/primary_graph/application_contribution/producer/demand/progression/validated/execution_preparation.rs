//! Suspend an admitted selected row until canonical owner application.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

/// Preparation has either reached an existing row or issued one Running phase.
pub enum OutputPreparation<'owner, Query, Value> {
    Reached(OwnStages<Query, Value>),
    Running(RunningOutputPreparation<'owner, Query, Value>),
}

/// Moves the real prepaid row and source into execution without another allocation.
pub struct RunningOutputPreparation<'owner, Query, Value> {
    pub selected_execution_finish: crate::domain_computation::primary_graph::application_output_demand::RunningSelectedExecution<'owner>,
    pub ordinary_readiness: Option<super::super::required_wave::performed::PublicationReadiness>,
    pub required_execution: crate::domain_computation::primary_graph::application_output_demand::RequiredOutputExecution,
    pub disclosure: ValidatedOutputDisclosure<Query, Value>,
    pub successor_of: Option<[u8; 32]>,
    pub commit_authority: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
}

mod coordination;
