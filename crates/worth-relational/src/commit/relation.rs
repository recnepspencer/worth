//! Relation epochs track changes that can affect branch authorization.

use worth_id::{CommitId, SchemaAspectId};

use crate::rows::{ClusterSpec, DisclosureInput, RowChange, SystemCluster};
use crate::schema::Schema;

/// The relation epoch of commit `id`, whose rows differ from its mainline
/// parent's by `changes`: itself when it moves a row authorization reads
/// from the branch, else its parent's `epoch`. A placement decides only
/// its own entity's rows, so placing a new entity or deleting one moves no
/// epoch (the entity's edges, which can decide other rows, are rows of
/// their own and move it when they go); moving an existing entity does. A
/// field a path rule's hop predicate compares decides other rows too, so
/// any change to an aspect holding one moves it.
pub(super) fn relation_epoch(
    schema: &Schema,
    changes: &[RowChange],
    (id, epoch): (CommitId, CommitId),
) -> CommitId {
    let compared = schema.policy().deciding_aspects();
    match changes
        .iter()
        .any(|change| moves_relation(&compared, change))
    {
        true => id,
        false => epoch,
    }
}

/// Whether `change` moves a row authorization reads from the branch: an
/// existing entity's placement, a relation edge, or a field a path rule's
/// hop predicate compares (one of `compared`, ascending).
pub(crate) fn moves_relation(compared: &[SchemaAspectId], change: &RowChange) -> bool {
    let decides = ClusterSpec::of(&change.key)
        .is_ok_and(|spec| spec.disclosure == DisclosureInput::DecidesOnBranch);
    match change.key.cluster() == SystemCluster::Directory.id() {
        true => match (&change.before, &change.after) {
            (Some(before), Some(after)) => decides && before.cell() != after,
            (None, _) | (_, None) => false,
        },
        false => {
            decides
                || (SystemCluster::of(change.key.cluster()).is_none()
                    && compared.binary_search(&change.key.aspect()).is_ok())
        }
    }
}
