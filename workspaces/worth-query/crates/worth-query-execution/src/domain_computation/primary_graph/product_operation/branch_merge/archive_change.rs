//! What an archive may carry of one commit, decided the same way where it is
//! exported and where it is imported.

use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    canonical_commit_authored_change, ReadmittedCanonicalCommit, RelationalAuthoredChange,
    RelationalAuthoredChangeRefusal,
};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::RecordRef;

use super::emergency_elevation::{refuse_transfer, ElevationKinds};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::{
    PrimaryGraphKindOwner as Owner, WorthQueryPrimaryGraphLayout,
};

/// Why a source's history cannot be carried to another Home.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryUnportableSource {
    /// A commit picks or reverts another, whose events only this Home names.
    Patch,
    /// A commit was itself imported. Its archive is what carries it.
    Imported,
    /// A commit changed a workflow's records, which their engine alone restores.
    Workflow,
    /// A commit changed records under persistent naming.
    Naming,
    /// A commit holds what is no ordinary authored value.
    Change(RelationalAuthoredChangeRefusal),
    /// A reference names a record created in the same commit.
    UnresolvedReference,
}

/// The application records `commit` authored. Platform records are the Home's
/// that recorded them; a commit recomputes its own, as a merge does.
pub(super) fn portable_change(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    layout: &WorthQueryPrimaryGraphLayout,
    elevation: &ElevationKinds,
    commit: &ReadmittedCanonicalCommit,
) -> Result<RelationalAuthoredChange, Denial> {
    let mut refused = None;
    let authored =
        canonical_commit_authored_change(runtime, execution, commit, |record, kind| match carries(
            layout, elevation, record, kind,
        ) {
            Ok(carried) => carried,
            Err(denial) => {
                refused.get_or_insert(denial);
                false
            }
        });
    match (refused, authored) {
        (Some(denial), _) => Err(denial),
        (None, Ok(records)) => Ok(records),
        (None, Err(RelationalAuthoredChangeRefusal::Request(cause))) => Err(Denial::Read(cause)),
        (None, Err(cause)) => Err(unportable(WorthQueryUnportableSource::Change(cause))),
    }
}

pub(super) const fn unportable(cause: WorthQueryUnportableSource) -> Denial {
    Denial::ReviewSourceNotPortable(cause)
}

fn carries(
    layout: &WorthQueryPrimaryGraphLayout,
    elevation: &ElevationKinds,
    record: &RecordRef,
    kind: KindId,
) -> Result<bool, Denial> {
    // A shared review kind is classified by each record: none of it is carried.
    let (owner, authority) = match record {
        RecordRef::Entity(_) => (
            layout.entity_kind_owner(kind),
            elevation.entity_by_kind(kind),
        ),
        RecordRef::Relation(_) => (
            layout.relation_kind_owner(kind),
            elevation.relation_by_kind(kind),
        ),
    };
    match owner.ok_or(Denial::RecordKindUnowned { kind: kind.0 })? {
        Owner::Application => {
            refuse_transfer(authority != Some(false))?;
            Ok(true)
        }
        Owner::Naming => Err(unportable(WorthQueryUnportableSource::Naming)),
        Owner::Workflow => Err(unportable(WorthQueryUnportableSource::Workflow)),
        Owner::RecomputedIndex | Owner::BranchCustody => Ok(false),
    }
}
