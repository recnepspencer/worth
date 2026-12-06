//! The reachability closures and path materializations a pin selected, for
//! authorization reads at the pinned root.
use super::*;

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    /// The reachability closure or path materialization this pin selected
    /// for `index`: its declared kind and the exact generation at the pinned
    /// root. `None` when the index is neither, or has no generation here.
    pub fn reachability_generation(
        &self,
        index: DerivedIndexId,
    ) -> Option<(
        &contracts::indexes::data::definition::DerivedIndexKind,
        branch::indexes::data::SharedDerivedIndexGeneration,
    )> {
        use contracts::indexes::data::definition::DerivedIndexKind as Kind;
        let pinned = self.indexes.get(&index)?;
        if !matches!(
            pinned.definition.kind,
            Kind::RelationReachability { .. } | Kind::AuthorizationPathMaterialization(_)
        ) {
            return None;
        }
        Some((
            &pinned.definition.kind,
            pinned.selection.materialized()?.clone(),
        ))
    }
}
