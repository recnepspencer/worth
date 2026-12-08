use super::PhysicalWalAppendPort;
use worth_store_physical_format::wal::WalSegmentArtifactIdentity;

/// The settled WAL inventory captured when a pass starts. An ordinary append
/// can extend the live segment while the pass retains its original byte end.
pub(in crate::physical_runtime) struct ScrubWalSpan {
    next: WalSegmentArtifactIdentity,
    last: WalSegmentArtifactIdentity,
    last_bytes: u64,
}

impl PhysicalWalAppendPort {
    pub(in crate::physical_runtime) fn scrub_wal_span(&self) -> Option<ScrubWalSpan> {
        let state = self
            .owner
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let last = state.segments.active()?;
        Some(ScrubWalSpan {
            next: state.segments.first()?.identity(),
            last: last.identity(),
            last_bytes: last.byte_count(),
        })
    }

    /// Takes the next retained segment from the captured span. A reclaimed
    /// member makes this pass stale instead of silently shrinking its scope.
    pub(in crate::physical_runtime) fn scrub_wal_segment(
        &self,
        span: &mut Option<ScrubWalSpan>,
    ) -> Result<Option<(WalSegmentArtifactIdentity, u64)>, crate::physical_runtime::ScrubStepDenial>
    {
        let Some(next) = span.as_mut() else {
            return Ok(None);
        };
        let state = self
            .owner
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (entry, successor) = state
            .segments
            .entry_and_successor(next.next)
            .ok_or(crate::physical_runtime::ScrubStepDenial::SourceChanged)?;
        let result = if next.next == next.last {
            let result = (entry.identity(), next.last_bytes);
            *span = None;
            result
        } else {
            next.next = successor
                .ok_or(crate::physical_runtime::ScrubStepDenial::SourceChanged)?
                .identity();
            (entry.identity(), entry.byte_count())
        };
        Ok(Some(result))
    }
}
