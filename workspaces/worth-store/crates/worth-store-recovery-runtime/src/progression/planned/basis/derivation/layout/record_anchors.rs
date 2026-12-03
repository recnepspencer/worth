//! Replay projects record anchors over the selected root exactly as the
//! interrupted publications planned them.

use super::*;
use worth_store_physical_format::{
    PersistedPhysicalRecoveryOperation as Semantic, PersistedRecordIdentity, RecordAnchorTable,
};

/// The anchors the staged root selects: the selected root's table advanced by
/// each pending anchored append, in WAL order. An advance that does not apply
/// to the replayed table, or a verified drop of an anchored record, refuses.
pub(super) fn projected_record_anchors(
    selection: &PhysicalSourceSelection,
    pending: &PendingProjectionBasis<'_>,
    verified_drops: &[PersistedRecordIdentity],
) -> Result<RecordAnchorTable, ExecutionBasisDenial> {
    let mut anchors = selection.root().selected().manifest().record_anchors();
    for projection in &pending.projections {
        if let Semantic::RecordAnchorsAdvanced(anchored) = projection.materialization().operation()
        {
            if projection
                .materialization()
                .source_root_generation()
                .checked_add(1)
                != Some(anchored.candidate_root_generation())
            {
                return Err(ExecutionBasisDenial::Invalid);
            }
            // One member's advances apply together or the replay refuses.
            anchors = anchors
                .advanced_all(anchored.advances())
                .map_err(|_| ExecutionBasisDenial::Invalid)?;
        }
    }
    if anchors
        .iter()
        .any(|anchor| verified_drops.binary_search(&anchor.record()).is_ok())
    {
        return Err(ExecutionBasisDenial::Invalid);
    }
    Ok(anchors)
}
