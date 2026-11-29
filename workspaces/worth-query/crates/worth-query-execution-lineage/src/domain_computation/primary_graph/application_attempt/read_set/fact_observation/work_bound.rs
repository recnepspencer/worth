//! Static observation work when no exact Native read quote is required.
use super::*;

/// The most work observing `key` can take, in the relational work units its
/// read is bounded by, or `None` when nothing bounds it. An entity or a field
/// is one record read, and an adjacency reads at most its declared units and
/// its anchor's list. A relation scans its source's whole outgoing
/// neighborhood, which no key declares a bound for.
pub fn observation_work_bound(key: &WorthQueryApplicationFactKey) -> Option<u64> {
    match key {
        WorthQueryApplicationFactKey::SourcePublication(_)
        | WorthQueryApplicationFactKey::ManagedIndexSource(_)
        | WorthQueryApplicationFactKey::AppliedSource(_)
        | WorthQueryApplicationFactKey::SourceReadAuthorization(_)
        | WorthQueryApplicationFactKey::StructuralWalk(_)
        | WorthQueryApplicationFactKey::ComponentSelection(_)
        | WorthQueryApplicationFactKey::Aggregate(_) => None,
        WorthQueryApplicationFactKey::Entity { .. }
        | WorthQueryApplicationFactKey::Field { .. }
        | WorthQueryApplicationFactKey::AspectPresence { .. } => Some(1),
        WorthQueryApplicationFactKey::RelationField(_)
        | WorthQueryApplicationFactKey::Relation { .. }
        | WorthQueryApplicationFactKey::PersistentGroup(_)
        | WorthQueryApplicationFactKey::PersistentNameHistory(_) => None,
        WorthQueryApplicationFactKey::Adjacency {
            maximum_work_units, ..
        } => u64::try_from(*maximum_work_units).ok()?.checked_add(1),
    }
}
