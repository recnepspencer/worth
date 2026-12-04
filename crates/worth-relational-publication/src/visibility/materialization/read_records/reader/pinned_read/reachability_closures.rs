//! The reachability closures a pin selected, for authorization reads at the
//! pinned root.
use super::*;

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    /// The reachability closure this pin selected for `index`: its declared
    /// relation and endpoint kinds and the exact generation at the pinned
    /// root. `None` when the index is not a closure or has no generation here.
    pub fn reachability_closure(
        &self,
        index: DerivedIndexId,
    ) -> Option<(
        contracts::identity::data::primitives::KindId,
        contracts::identity::data::primitives::KindId,
        branch::indexes::data::SharedDerivedIndexGeneration,
    )> {
        let pinned = self.indexes.get(&index)?;
        let contracts::indexes::data::definition::DerivedIndexKind::RelationReachability {
            relation_kind,
            entity_kind,
            ..
        } = pinned.definition.kind
        else {
            return None;
        };
        Some((relation_kind, entity_kind, pinned.generation.clone()?))
    }
}
