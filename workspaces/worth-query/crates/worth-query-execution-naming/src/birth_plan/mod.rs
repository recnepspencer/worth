//! Execution-time birth-plan and posture assembly over lowered installed name
//! schemes.

mod assembly;
mod group_partition;
mod pending;
mod postures;

pub use assembly::{ExecutionNameBirthPlan, ExecutionNameBirthPlanBuilder};
pub use pending::{ExecutionPendingEntityBirth, ExecutionPendingRelationBirth};
pub use postures::{ExecutionNamedMergeKeeper, ExecutionSplitChildSpec};
