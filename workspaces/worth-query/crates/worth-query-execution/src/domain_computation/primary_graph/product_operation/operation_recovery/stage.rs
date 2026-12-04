//! Caller-visible postures that retain an operation's recovery custody.
use super::RecoverableOperation;
use crate::basis::WorthQueryProductBranchAdmissionDenial;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

/// The step at which recovery stopped.
pub enum RecoveryStage<Op: RecoverableOperation> {
    ExecutionDenied(WorthQueryAdvancementDenial),
    StaleOccurrence,
    SourceSelection(WorthQueryProductBranchAdmissionDenial),
    Inspection,
    OwnerSettlement,
    AdoptionPreparation,
    ReopenRequired,
    ReleaseRequired,
    AdoptionPublication,
    RecoveryHandoff,
    OwnerCleanup,
    Operation(Op::Denial),
}

impl<Op: RecoverableOperation> PartialEq for RecoveryStage<Op>
where
    Op::Denial: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ExecutionDenied(left), Self::ExecutionDenied(right)) => left == right,
            (Self::SourceSelection(left), Self::SourceSelection(right)) => left == right,
            (Self::Operation(left), Self::Operation(right)) => left == right,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

impl<Op: RecoverableOperation> Eq for RecoveryStage<Op> where Op::Denial: Eq {}

impl<Op: RecoverableOperation> std::fmt::Debug for RecoveryStage<Op>
where
    Op::Denial: std::fmt::Debug,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ExecutionDenied(cause) => {
                return f.debug_tuple("ExecutionDenied").field(cause).finish()
            }
            Self::SourceSelection(cause) => {
                return f.debug_tuple("SourceSelection").field(cause).finish()
            }
            Self::Operation(cause) => return f.debug_tuple("Operation").field(cause).finish(),
            Self::StaleOccurrence => "StaleOccurrence",
            Self::Inspection => "Inspection",
            Self::OwnerSettlement => "OwnerSettlement",
            Self::AdoptionPreparation => "AdoptionPreparation",
            Self::ReopenRequired => "ReopenRequired",
            Self::ReleaseRequired => "ReleaseRequired",
            Self::AdoptionPublication => "AdoptionPublication",
            Self::RecoveryHandoff => "RecoveryHandoff",
            Self::OwnerCleanup => "OwnerCleanup",
        })
    }
}
