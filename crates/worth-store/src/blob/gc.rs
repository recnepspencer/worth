//! Reachability collection of blobs and chunks, a bounded slice at a time.

use std::collections::BTreeSet;

use worth_id::usize_to_u64;

use crate::blob::object::ObjectRecord;
use crate::blob::{
    fanout_name, parse_hex, span_key, BlobId, BlobStore, ChunkId, CHUNKS_DIR, OBJECTS_DIR,
};
use crate::kernel::{
    budget_admits, plan_reclaim_intent, ReachSpan, ReclaimBudget, ReclaimCoverage, ReclaimVerdict,
};
use crate::media::read_all;
use crate::{Error, Media};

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
    pub bytes_removed: u64,
    /// Admitted garbage left for a later pass because the limits were reached.
    pub more_remaining: bool,
}

/// Every `name` under a fanout directory, as ids.
fn fanout_ids(media: &dyn Media, dir: &str) -> Result<Vec<[u8; 32]>, Error> {
    let mut ids = Vec::new();
    for bucket in media.list(dir)? {
        for file in media.list(&format!("{dir}/{bucket}"))? {
            if let Some(id) = parse_hex(&file)
                && file.starts_with(&bucket)
            {
                ids.push(id);
            }
        }
    }
    Ok(ids)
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
    /// staging lease references, within `limits`.
    ///
    /// A blob committed since the last checkpoint is never collected: no
    /// live set the caller computed can cover it yet. A chunk named by an open
    /// or resumable lease is an obligation and is never collected.
    pub fn reclaim_within_budget(
        &self,
        live: &[BlobId],
        limits: ReclaimLimits,
    ) -> Result<ReclaimReport, Error> {
        let media = self.inner.media.as_ref();
        let state = self.inner.state();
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
        let live_keys: BTreeSet<u64> = live.iter().map(|blob| span_key(&blob.to_bytes())).collect();

        let mut kept_chunks = BTreeSet::new();
        for id in fanout_ids(media, OBJECTS_DIR)? {
            let name = fanout_name(OBJECTS_DIR, &id);
            let bytes = read_all(media, &name)?;
            let record = ObjectRecord::decode(&name, &bytes)?;
            let coverage = if state.young.contains(&BlobId::from_bytes(id)) {
                ReclaimCoverage::Uncovered
            } else {
                ReclaimCoverage::CanonicalSuccessor
            };
            let reach = meeting(&live_keys, OBJECT_SPACE, &id);
            let verdict = plan_reclaim_intent(&[span(OBJECT_SPACE, &id)], &reach, &[], coverage);
            let size = usize_to_u64(bytes.len());
            if verdict == ReclaimVerdict::Admit && pass.admits(size) {
                media.remove(&name)?;
                report.objects_removed += 1;
                report.bytes_removed += size;
            } else {
                kept_chunks.extend(record.chunks.iter().map(span_key));
            }
        }

        let mut obligations = BTreeSet::new();
        for open in state.leases.values() {
            obligations.extend(open.record.chunks.iter().chain(&open.pending).map(span_key));
        }
        for id in fanout_ids(media, CHUNKS_DIR)? {
            let reach = meeting(&kept_chunks, CHUNK_SPACE, &id);
            let owed = meeting(&obligations, CHUNK_SPACE, &id);
            let verdict = plan_reclaim_intent(
                &[span(CHUNK_SPACE, &id)],
                &reach,
                &owed,
                ReclaimCoverage::CanonicalSuccessor,
            );
            if verdict != ReclaimVerdict::Admit {
                continue;
            }
            let name = fanout_name(CHUNKS_DIR, &id);
            let len = media.stat(&name)?.unwrap_or(0);
            if pass.admits(len) {
                media.remove(&name)?;
                report.chunks_removed += 1;
                report.bytes_removed += len;
            }
        }
        report.more_remaining = pass.more;
        Ok(report)
    }
}

/// A chunk id, for the scrubber's ordered walk.
pub(crate) fn chunk_ids(media: &dyn Media) -> Result<Vec<ChunkId>, Error> {
    let mut ids = fanout_ids(media, CHUNKS_DIR)?;
    ids.sort();
    Ok(ids)
}
