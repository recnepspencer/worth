//! Budgeted traversal of the selected on-media root and WAL.
use super::{cancellation::ScrubRegistration, PhysicalIntegrityScrubOwner};
use crate::physical_runtime::{stability::PhysicalRootReadLease, RuntimeIdentity};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use worth_execution::MonotonicClock;
use worth_store_physical_backend::ReadOnlyArtifactTree;
use worth_store_physical_format::store_namespace::{
    StableStoreIdentity, STORE_NAMESPACE_IDENTITY_RECORD_LENGTH,
};

mod denial;
pub use denial::ScrubStepDenial;
mod extent;
mod media;
mod records;
mod wal;

pub(in crate::physical_runtime) use media::LiveScrubMedia;
use media::ScrubMedia;
use records::RecordWalk;
use wal::WalWalk;
pub use worth_store_physical_format::integrity::{
    PhysicalArtifactScope, PhysicalByteRange, PhysicalDamageCause, PhysicalIntegrityRejection,
};

/// Byte ceiling on physical reads and a cooperative time limit between I/O
/// windows. A synchronous OS call already underway can outlast the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrubBudget {
    pub max_bytes_read: u64,
    pub max_duration: Duration,
}

/// A typed physical-integrity finding at an expected artifact and byte range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrityFinding {
    artifact: worth_store_physical_format::PhysicalArtifactReadTarget,
    rejection: PhysicalIntegrityRejection,
}

impl IntegrityFinding {
    pub const fn artifact(&self) -> worth_store_physical_format::PhysicalArtifactReadTarget {
        self.artifact
    }

    pub const fn rejection(&self) -> PhysicalIntegrityRejection {
        self.rejection
    }

    pub const fn scope(&self) -> PhysicalArtifactScope {
        self.rejection.scope()
    }
}

/// The verification and acquisition counters describe this step only.
#[derive(Debug)]
pub struct ScrubStepReport {
    pub cursor: Option<ScrubCursor>,
    pub pages_verified: u64,
    pub extents_verified: u64,
    pub blob_chunks_verified: u64,
    pub wal_frames_verified: u64,
    /// Canonical bytes in the frames that verified in this step. A resumed
    /// WAL frame can include bytes acquired in earlier steps.
    pub bytes_verified: u64,
    pub bytes_read: u64,
    pub findings: Vec<IntegrityFinding>,
    pub(super) store: StableStoreIdentity,
}

impl ScrubStepReport {
    fn new(store: StableStoreIdentity) -> Self {
        Self {
            cursor: None,
            pages_verified: 0,
            extents_verified: 0,
            blob_chunks_verified: 0,
            wal_frames_verified: 0,
            bytes_verified: 0,
            bytes_read: 0,
            findings: Vec::new(),
            store,
        }
    }
}

/// Move-only continuation tied to the same runtime or directory observer.
pub struct ScrubCursor {
    source: SourceBinding,
    store: StableStoreIdentity,
    records: RecordWalk,
    wal: WalWalk,
}

enum SourceBinding {
    Live {
        runtime: RuntimeIdentity,
        lease: PhysicalRootReadLease,
        _registration: Arc<ScrubRegistration>,
    },
    Directory(Arc<()>),
}

impl fmt::Debug for ScrubCursor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ScrubCursor").finish_non_exhaustive()
    }
}

impl ScrubCursor {
    pub(in crate::physical_runtime) fn new_live(
        runtime: RuntimeIdentity,
        lease: PhysicalRootReadLease,
        store: StableStoreIdentity,
        format: worth_store_physical_format::PhysicalRecordFormatDeclaration,
        root: u64,
        wal: Option<crate::physical_runtime::durability::ScrubWalSpan>,
        owner: &PhysicalIntegrityScrubOwner,
    ) -> Result<Self, ScrubStepDenial> {
        let (_, registration) = owner.register().map_err(ScrubStepDenial::Admission)?;
        Ok(Self {
            source: SourceBinding::Live {
                runtime,
                lease,
                _registration: registration,
            },
            store,
            records: RecordWalk::at_root(format, root),
            wal: WalWalk::live(wal),
        })
    }

    pub(in crate::physical_runtime) fn step_live(
        self,
        runtime: RuntimeIdentity,
        media: &LiveScrubMedia<'_>,
        budget: ScrubBudget,
        clock: MonotonicClock,
        started: Instant,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        match &self.source {
            SourceBinding::Live {
                runtime: bound,
                lease,
                ..
            } if *bound == runtime => {
                lease
                    .require_live()
                    .map_err(ScrubStepDenial::RootProtection)?;
            }
            _ => return Err(ScrubStepDenial::ForeignCursor),
        }
        self.step(
            &ScrubMedia::Live(media),
            StepLimit::new(budget, clock, started)?,
            0,
        )
    }

    fn step(
        mut self,
        media: &ScrubMedia<'_>,
        mut limit: StepLimit,
        initial_bytes: u64,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        let mut report = ScrubStepReport::new(self.store);
        report.bytes_read = initial_bytes;
        // Limits retained findings even when media is absent and reads cost
        // zero bytes. Metadata-only cursor advances are subject to this limit too.
        for _ in 0..256 {
            if limit.expired() {
                break;
            }
            let progress = if self.records.done() {
                self.wal
                    .advance(self.store, media, &mut limit, &mut report)?
            } else {
                self.records
                    .advance(self.store, media, &mut limit, &mut report)?
            };
            match progress {
                Advance::Advanced => {}
                Advance::StepFull => break,
                Advance::Done => return Ok(report),
            }
        }
        report.cursor = Some(self);
        Ok(report)
    }
}

/// Opens an existing Store with only diagnostic read access. Run against a
/// closed directory or a stable copy. The live Home API pins its selected root.
pub struct DirectoryScrub {
    media: ReadOnlyArtifactTree,
    binding: Arc<()>,
}

impl DirectoryScrub {
    pub fn open(path: &std::path::Path) -> Result<Self, ScrubStepDenial> {
        Ok(Self {
            media: ReadOnlyArtifactTree::open(path).map_err(ScrubStepDenial::Directory)?,
            binding: Arc::new(()),
        })
    }

    pub fn scrub_step(
        &self,
        cursor: Option<ScrubCursor>,
        budget: ScrubBudget,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        let clock = MonotonicClock::system();
        let started = clock.now();
        let mut limit = StepLimit::new(budget, clock, started)?;
        let mut identity_bytes = 0;
        let cursor = match cursor {
            Some(cursor) => match &cursor.source {
                SourceBinding::Directory(bound) if Arc::ptr_eq(bound, &self.binding) => cursor,
                _ => return Err(ScrubStepDenial::ForeignCursor),
            },
            None => {
                identity_bytes = STORE_NAMESPACE_IDENTITY_RECORD_LENGTH as u64;
                limit.require_first_read(identity_bytes)?;
                let store = self
                    .media
                    .read_identity()
                    .map_err(ScrubStepDenial::Directory)?;
                ScrubCursor {
                    source: SourceBinding::Directory(self.binding.clone()),
                    store,
                    records: RecordWalk::from_catalog(),
                    wal: WalWalk::default(),
                }
            }
        };
        cursor.step(&ScrubMedia::Directory(&self.media), limit, identity_bytes)
    }
}

enum Advance {
    Advanced,
    StepFull,
    Done,
}

struct StepLimit {
    limit: u64,
    remaining: u64,
    duration: Duration,
    started: Instant,
    clock: MonotonicClock,
}

impl StepLimit {
    fn new(
        budget: ScrubBudget,
        clock: MonotonicClock,
        started: Instant,
    ) -> Result<Self, ScrubStepDenial> {
        validate_budget(budget)?;
        Ok(Self {
            limit: budget.max_bytes_read,
            remaining: budget.max_bytes_read,
            duration: budget.max_duration,
            started,
            clock,
        })
    }

    fn expired(&self) -> bool {
        self.clock.now().saturating_duration_since(self.started) >= self.duration
    }

    fn fund(&mut self, bytes: u64) -> Result<bool, ScrubStepDenial> {
        if bytes > self.limit {
            return Err(ScrubStepDenial::BudgetTooSmall {
                required_bytes: bytes,
            });
        }
        if bytes > self.remaining || self.expired() {
            return Ok(false);
        }
        self.remaining -= bytes;
        Ok(true)
    }

    fn require_first_read(&mut self, bytes: u64) -> Result<(), ScrubStepDenial> {
        self.remaining =
            self.remaining
                .checked_sub(bytes)
                .ok_or(ScrubStepDenial::BudgetTooSmall {
                    required_bytes: bytes,
                })?;
        Ok(())
    }
}

pub(in crate::physical_runtime) fn validate_budget(
    budget: ScrubBudget,
) -> Result<(), ScrubStepDenial> {
    if budget.max_bytes_read == 0 || budget.max_duration.is_zero() {
        Err(ScrubStepDenial::InvalidBudget)
    } else {
        Ok(())
    }
}
