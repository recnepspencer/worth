//! Keep the settled CoW roots without opening a live snapshot until
//! the reviewer requests a pin. No synthetic commit is made durable.
use crate::commit::Tx;
use crate::git::Snapshot;
use crate::rows::OUTPUTS;
use crate::view::Landing;
use crate::{Error, ReadView};
use std::sync::Arc;
use worth_id::{BranchId, CommitId};
use worth_merge::MergePlanDigest;

#[derive(Clone)]
pub struct MergeCandidate(Arc<ReadView>);

impl std::fmt::Debug for MergeCandidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MergeCandidate")
    }
}

impl MergeCandidate {
    pub(super) fn new(
        view: &ReadView,
        source: BranchId,
        from: CommitId,
        digest: MergePlanDigest,
        snapshot: Snapshot,
    ) -> Self {
        let mut candidate = view
            .clone()
            .over_candidate(snapshot, from, digest.as_bytes());
        candidate.candidate_source = Some(source);
        Self(Arc::new(candidate))
    }

    pub(super) fn selected(
        candidate: Option<Self>,
        views: &Option<(ReadView, ReadView)>,
        source: BranchId,
        up_to_date: bool,
        fast_forward: bool,
    ) -> Option<Self> {
        if !up_to_date && !fast_forward {
            return candidate;
        }
        let (view, other) = views.as_ref()?;
        let mut selected = view.clone();
        if fast_forward {
            selected.selected = other.selected.clone();
        }
        selected.candidate_source = Some(source);
        Some(Self(Arc::new(selected)))
    }

    pub(super) fn view(&self) -> &ReadView {
        &self.0
    }

    /// A fresh target view from the same home and reader supplies the pin.
    pub fn pin(&self, current: &ReadView) -> Result<ReadView, Error> {
        self.0.pin_candidate(current)
    }
}

/// What the merge `tx` holds would land on `view`'s head, as its audience
/// would see it there.
pub(super) fn landing(
    view: &ReadView,
    tx: &Tx,
    source: &ReadView,
    rows: &crate::rows::RowSpace,
) -> Result<Landing, Error> {
    let changes = tx.rows.changes()?;
    let authored = changes.iter().filter(|change| change.phase != OUTPUTS);
    let keys = authored.map(|change| change.key).collect();
    view.landing_onto(rows, source, keys)
}
