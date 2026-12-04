use super::super::super::registry::InstalledProducerProvider;
use super::super::disclosure::ValidatedOutputDisclosure;
use super::*;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
mod entry;
mod ready;
use ready::ReadyCertification;
mod execution_completion;
mod execution_preparation;
mod execution_progression;
mod running_execution;
use execution_preparation::{OutputPreparation, RunningOutputPreparation};
pub mod schedule_progression;
mod source_guard;
pub use execution_completion::CompletionRefusal;
pub enum ExecutionPreparation<'owner, Query, Value> {
    Reached(OwnStages<Query, Value>),
    Planned(crate::domain_computation::primary_graph::application_contribution::producer::execution::prepared_plan::OwnerPlan<'owner, CheckpointProgress, CompletionRefusal>),
}

use schedule_progression::CheckpointProgress;
pub use schedule_progression::OwnPublication;
use schedule_progression::OwnStages;
use schedule_progression::ScheduleProgression;
use source_guard::SourceGuard;

mod coordination;
