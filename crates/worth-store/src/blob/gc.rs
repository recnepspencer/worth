//! Reachability collection of blobs and chunks, a bounded slice at a time.

use std::collections::BTreeSet;

use crate::blob::index_file::persist;
use crate::blob::segment::chunk_payload;
use crate::blob::store::BlobsState;
use crate::blob::{object::ObjectRecord, span_key, BlobId, BlobStore};
use crate::kernel::{
    budget_admits, plan_reclaim_intent, ReachSpan, ReclaimBudget, ReclaimCoverage, ReclaimVerdict,
};
use crate::Error;

const OBJECT_SPACE: u64 = 2;
const CHUNK_SPACE: u64 = 3;

/// How much one collection pass may delete.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReclaimLimits {
    max_artifacts: u64,
    max_bytes: u64,
}

impl ReclaimLimits {
    pub const fn new(max_artifacts: u64, max_bytes: u64) -> Self {
        Self {
            max_artifacts,
            max_bytes,
        }
    }

    pub const UNBOUNDED: Self = Self::new(u64::MAX, u64::MAX);
}

/// What one collection pass deleted.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReclaimReport {
    pub objects_removed: u64,
    pub chunks_removed: u64,
    /// The record and chunk bytes no longer stored.
    pub bytes_removed: u64,
    /// Admitted garbage left for a later pass because the limits were reached.
    pub more_remaining: bool,
    /// Sealed segments unlinked because nothing in them was live any more.
    pub segments_removed: u64,
    /// Mostly dead sealed segments whose live frames were copied forward.
    pub segments_compacted: u64,
}

fn span(space: u64, id: &[u8; 32]) -> ReachSpan {
    ReachSpan {
        space,
        key: span_key(id),
        first: 0,
        last: 0,
    }
}

/// The protected spans that share `id`'s key (at most a handful).
fn meeting(protected: &BTreeSet<u64>, space: u64, id: &[u8; 32]) -> Vec<ReachSpan> {
    let key = span_key(id);
    protected
        .range(key..=key)
        .map(|&key| ReachSpan {
            space,
            key,
            first: 0,
            last: 0,
        })
        .collect()
}

struct Pass {
    budget: ReclaimBudget,
    artifacts: u64,
    bytes: u64,
    more: bool,
}

impl Pass {
    /// Whether the verified budget check admits one more artifact.
    fn admits(&mut self, bytes: u64) -> bool {
        if budget_admits(self.artifacts, self.bytes, bytes, self.budget) {
            self.artifacts += 1;
            self.bytes += bytes;
            true
        } else {
            self.more = true;
            false
        }
    }
}

impl BlobStore {
    /// Deletes stored blobs outside `live` and chunks no remaining blob or
    /// staging lease references, within `limits`, then reclaims the disk
    /// they held: a sealed segment left with nothing live is unlinked, and
    /// the deadest one past the compaction threshold is compacted.
    ///
    /// A blob committed since the last checkpoint is never collected: no
    /// live set the caller computed can cover it yet. A chunk named by an open
    /// or resumable lease is an obligation and is never collected. The
    /// pass's deletions are persisted before it returns.
    pub fn reclaim_within_budget(
        &self,
        live: &[BlobId],
        limits: ReclaimLimits,
    ) -> Result<ReclaimReport, Error> {
        if self.inner.clustered {
            return Err(Error::ForeignCommit);
        }
        self.collect(live, limits)
    }

    /// Only ClusterStore constructs the complete post-publication live set.
    pub(crate) fn reclaim_voter(&self, live: &[BlobId]) -> Result<(), Error> {
        if !self.inner.clustered {
            return Err(Error::ForeignCommit);
        }
        self.collect(live, ReclaimLimits::UNBOUNDED).map(drop)
    }

    fn collect(&self, live: &[BlobId], limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        let mut state = self.inner.state()?;
        let budget = ReclaimBudget {
            max_artifacts: limits.max_artifacts,
            max_bytes: limits.max_bytes,
        };
        let mut pass = Pass {
            budget,
            artifacts: 0,
            bytes: 0,
            more: false,
        };
        let mut report = ReclaimReport::default();
        let live_keys: BTreeSet<u64> = live
            .iter()
            .chain(state.pins.keys())
            .chain(state.archive_pins.keys())
            .map(|blob| span_key(&blob.to_bytes()))
            .collect();

        let mut kept_chunks = BTreeSet::new();
        let objects: Vec<_> = state.index.objects().map(|(b, e)| (b, e.at)).collect();
        for (blob, at) in objects {
            let id = blob.to_bytes();
            let coverage = if state.young.contains(&blob) {
                ReclaimCoverage::Uncovered
            } else {
                ReclaimCoverage::CanonicalSuccessor
            };
            let reach = meeting(&live_keys, OBJECT_SPACE, &id);
            let verdict = plan_reclaim_intent(&[span(OBJECT_SPACE, &id)], &reach, &[], coverage);
            if verdict == ReclaimVerdict::Admit && pass.admits(at.len) {
                state.index.remove_object(blob);
                report.objects_removed += 1;
                report.bytes_removed += at.len;
            } else {
                let record: ObjectRecord = self.object_at(blob, at)?;
                kept_chunks.extend(record.chunks.iter().map(span_key));
            }
        }

        let mut obligations = BTreeSet::new();
        for open in state.leases.values() {
            let owed = open.record.chunks.iter().chain(&open.pending);
            obligations.extend(owed.map(span_key));
        }
        let chunks: Vec<_> = state.index.chunks().collect();
        for (id, at) in chunks {
            let reach = meeting(&kept_chunks, CHUNK_SPACE, &id);
            let owed = meeting(&obligations, CHUNK_SPACE, &id);
            let verdict = plan_reclaim_intent(
                &[span(CHUNK_SPACE, &id)],
                &reach,
                &owed,
                ReclaimCoverage::CanonicalSuccessor,
            );
            let len = chunk_payload(at);
            if verdict == ReclaimVerdict::Admit && pass.admits(len) {
                state.index.remove_chunk(&id);
                report.chunks_removed += 1;
                report.bytes_removed += len;
            }
        }
        report.more_remaining = pass.more;
        self.reclaim_segments(&mut state, &mut report)?;
        Ok(report)
    }

    /// Compacts at most one segment, persists the index, then unlinks
    /// every sealed segment nothing live remains in.
    fn reclaim_segments(
        &self,
        state: &mut BlobsState,
        report: &mut ReclaimReport,
    ) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        if self.inner.clustered {
            state.index.seal_dead_tail();
        }
        if self.compact_one(&mut state.index)? {
            report.segments_compacted += 1;
        }
        persist(&mut state.index, media)?;
        let empty: Vec<u64> = state
            .index
            .sealed()
            .filter(|(_, segment)| segment.live == 0)
            .map(|(id, _)| id)
            .collect();
        for segment in empty {
            self.unlink_segment(&mut state.index, segment)?;
            report.segments_removed += 1;
        }
        Ok(())
    }
}
