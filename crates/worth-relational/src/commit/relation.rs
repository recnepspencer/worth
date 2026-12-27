//! Relation epochs track changes that can affect branch authorization.

use std::collections::BTreeSet;
use worth_authz::RelationKind;
use worth_id::CommitId;

use crate::rows::{directory_key, ClusterSpec, DisclosureInput, Edge, ReferentialRule, RowChange};
use crate::schema::Schema;

/// The relation epoch of commit `id`, whose rows differ from its mainline
/// parent's by `changes`: itself when it moves a row authorization reads
/// from the branch, else its parent's `epoch`. A placement decides only
/// its own entity's rows, so placing a new entity or deleting one moves no
/// epoch (any deciding edges removed with it have their own rows).
/// Moving an existing entity does. A field a path rule's hop predicate
/// compares decides other rows too, so any change to its aspect moves it.
pub(super) fn relation_epoch(
    schema: &Schema,
    changes: &[RowChange],
    (id, epoch): (CommitId, CommitId),
) -> CommitId {
    // A class child cannot itself own a class. Its inheritance edge
    // decides no surviving row when it comes or goes with the child.
    // Any other deciding edges touching it are checked independently.
    let placements = std::cell::OnceCell::new();
    let decides = moves_relation(schema);
    let moves = changes.iter().filter(|c| decides(c)).any(|change| {
        let Some(edge) = Edge::from_row(&change.key) else {
            return true;
        };
        let kind = RelationKind::new(edge.kind);
        let policy = schema.policy();
        if change.before.is_some() == change.after.is_some()
            || !schema.is_class_edge(edge)
            || policy
                .conflict_rules()
                .iter()
                .any(|(rule, _)| *rule == kind)
            || policy
                .path_rules()
                .iter()
                .any(|rule| rule.hops().iter().any(|hop| hop.relation() == kind))
        {
            return true;
        }
        let transitions = placements.get_or_init(|| {
            changes
                .iter()
                .filter(|c| {
                    c.before.is_some() != c.after.is_some()
                        && c.key == directory_key(c.key.entity())
                })
                .map(|c| (c.key.entity(), c.after.is_some()))
                .collect::<BTreeSet<_>>()
        });
        !transitions.contains(&(edge.from, change.after.is_some()))
    });
    match moves {
        true => id,
        false => epoch,
    }
}

/// Whether landing `changes` leaves its parent's relation epoch standing.
pub(crate) fn keeps_epoch(schema: &Schema, changes: &[RowChange]) -> bool {
    let (moved, kept) = (CommitId::from_bytes([1; 32]), CommitId::from_bytes([0; 32]));
    relation_epoch(schema, changes, (moved, kept)) == kept
}

/// Build the same batch predicate for epoch advancement and live disclosure.
/// Both edge halves are candidates, but only inheritance (including every
/// co-disclosure `via`), conflicts and path hops read an edge as authority.
/// Application aspect ids and relation kinds are separate namespaces.
pub fn moves_relation(schema: &Schema) -> impl Fn(&RowChange) -> bool {
    let policy = schema.policy();
    let relations = policy.deciding_relations();
    let compared = policy.deciding_aspects();
    move |change| {
        let key = &change.key;
        if key.bundled() {
            return compared.binary_search(&key.aspect()).is_ok();
        }
        let Ok(spec) = ClusterSpec::of(key) else {
            return false;
        };
        if spec.disclosure != DisclosureInput::DecidesOnBranch {
            return false;
        }
        if spec.referential == ReferentialRule::Directory {
            return matches!((&change.before, &change.after),
                (Some(before), Some(after)) if before.cell() != after);
        }
        // Placing or erasing a settled row decides nothing about another, as
        // for any row, and its witnesses are fixed while it stands.
        if spec.referential == ReferentialRule::Witness {
            return false;
        }
        spec.referential != ReferentialRule::HalfEdge
            || relations
                .binary_search(&RelationKind::new(key.aspect().get()))
                .is_ok()
    }
}

impl Schema {
    /// Whether this edge supplies the owner of a co-disclosed child.
    pub fn is_class_edge(&self, edge: Edge) -> bool {
        self.classes()
            .child(edge.from.table())
            .is_some_and(|class| class.via == edge.kind)
    }
}
