use crate::{
    ArenaRangeSummary, BlobSelection, InspectionDenial as Denial, InspectionDenialKind as Kind,
    StoreInspection,
};
use serde::{Deserialize, Serialize};

const CURSOR_VERSION: u16 = 1;
const PROGRESS_INTERVAL: u64 = 1024;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationCursor {
    version: u16,
    media_fingerprint: [u8; 32],
    root_generation: u64,
    records_complete: u64,
}

#[derive(Debug, Serialize)]
pub struct VerificationSummary {
    pub root_generation: u64,
    pub records_verified: u64,
    pub payload_bytes: u64,
    pub wal_frames: u64,
    pub blob_generations: u64,
    pub arena_ranges: ArenaRangeSummary,
    pub cursor: VerificationCursor,
}

impl StoreInspection {
    pub fn verify(
        &self,
        resume: Option<VerificationCursor>,
        mut progress: impl FnMut(VerificationCursor) -> Result<(), Denial>,
    ) -> Result<VerificationSummary, Denial> {
        let mut cursor = VerificationCursor {
            version: CURSOR_VERSION,
            media_fingerprint: self.snapshot(),
            root_generation: self.root.manifest.generation(),
            records_complete: 0,
        };
        let reported_prefix = cursor.validate_resume(resume, self.root.manifest.record_count())?;
        if self.wal.incomplete_tail_bytes != 0 {
            return Err(Denial::damaged("incomplete_wal_tail"));
        }
        let records = self.records();
        let arena_ranges = records.verify_arena_ranges()?;
        records.verify_membership()?;
        records.verify_root_bindings()?;
        let mut payload_bytes = 0_u64;
        records.visit_routes(&mut |placement| {
            records.verify_record(placement)?;
            payload_bytes = payload_bytes
                .checked_add(placement.payload_bytes())
                .ok_or_else(|| Denial::damaged("payload_byte_count"))?;
            cursor.records_complete += 1;
            if cursor.records_complete > reported_prefix
                && cursor.records_complete.is_multiple_of(PROGRESS_INTERVAL)
            {
                progress(cursor)?;
            }
            Ok(())
        })?;
        let blobs = records.list_blobs(&BlobSelection::default(), true, |_| Ok(()))?;
        self.require_unchanged()?;
        Ok(VerificationSummary {
            root_generation: cursor.root_generation,
            records_verified: cursor.records_complete,
            payload_bytes,
            wal_frames: self.wal.frames,
            blob_generations: blobs.matched_generations,
            arena_ranges,
            cursor,
        })
    }
}

impl VerificationCursor {
    pub const fn records_complete(self) -> u64 {
        self.records_complete
    }

    fn validate_resume(self, resume: Option<Self>, record_count: u64) -> Result<u64, Denial> {
        let Some(resume) = resume else {
            return Ok(0);
        };
        if resume.version != self.version
            || resume.media_fingerprint != self.media_fingerprint
            || resume.root_generation != self.root_generation
            || resume.records_complete > record_count
        {
            return Err(Denial::new(Kind::InvalidCursor, "verification_cursor"));
        }
        // A supplied cursor resumes reporting. It conveys no integrity
        // authority to skip validating the previously reported prefix.
        Ok(resume.records_complete)
    }
}
