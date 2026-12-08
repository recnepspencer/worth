//! Certification-only production barrier event recorder and Store mutant toggles
//! (`#[cfg(any(test, feature = "certification-test-authority"))]`, zero release surface).
#[path = "barrier_trace_codec.rs"]
mod codec;

use std::cell::Cell;
use std::fs::OpenOptions;
use std::io::Write;
#[cfg(feature = "certification-test-authority")]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
#[cfg(feature = "certification-test-authority")]
use std::sync::MutexGuard;

/// One real production barrier firing inside `worth-store` / `worth-store-application`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalBarrierEvent {
    WalGroupFlushed {
        end_lsn: u64,
    },
    RootManifestReplaced {
        root_generation: u64,
    },
    /// A WAL-first commit's root became the committed root readers see,
    /// after its WAL barrier; checkpoint later replaces the root manifest.
    CommittedRootAdvanced {
        root_generation: u64,
    },
    CheckpointSealed {
        root_generation: u64,
        covered_end_lsn: u64,
    },
    PinAcquired {
        pin: u64,
        parent: Option<u64>,
        root_generation: u64,
    },
    PinLoanAcquired {
        pin: u64,
    },
    PinLoanReleased {
        pin: u64,
    },
    PinExpiring {
        pin: u64,
    },
    PinExpired {
        pin: u64,
    },
    PinsRestored {
        live_pins: usize,
    },
    ReclaimIntentDurable {
        arena: u64,
        offset: u64,
        length: u64,
        source_root: u64,
        candidate_root: u64,
    },
    FreeSpaceRootPublished {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
    },
    ReclaimCompleteDurable {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
        fence_seq: u64,
    },
    WritebackClaimed {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
        fence_seq: u64,
    },
    WritebackCompleted {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
        fence_seq: u64,
    },
    WritebackFenceBlocked {
        arena: u64,
        offset: u64,
        length: u64,
        overlapping: u32,
    },
    WritebackFenceDrained {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
        fence_seq: u64,
    },
    ExtentAdmittedToAllocator {
        arena: u64,
        offset: u64,
        length: u64,
        root_generation: u64,
        fence_seq: u64,
    },
    CandidateExtentCancelled {
        arena: u64,
        offset: u64,
        length: u64,
        resolution_lsn: u64,
    },
    StaleWritebackRefused {
        arena: u64,
        offset: u64,
        length: u64,
        attempted_root_gen: u64,
        attempted_fence_seq: u64,
    },
    RecoveryStage {
        stage: String,
        root_generation: u64,
    },
    #[cfg(feature = "certification-test-authority")]
    HistoryPrefixRetired {
        commit_id: u64,
    },
    #[cfg(feature = "certification-test-authority")]
    RetainedBasisTokenIssued {
        commit_id: u64,
    },
    #[cfg(feature = "certification-test-authority")]
    CursorResumed {
        commit_id: u64,
    },
    #[cfg(feature = "certification-test-authority")]
    CursorResumeRefused {
        commit_id: u64,
    },
    #[cfg(feature = "certification-test-authority")]
    CursorLoanReleased {
        commit_id: u64,
    },
}

struct ActiveTrace {
    events: Vec<PhysicalBarrierEvent>,
    mirror_path: Option<std::path::PathBuf>,
}

static TRACE_ACTIVE: AtomicBool = AtomicBool::new(false);
static ACTIVE_TRACE: Mutex<Option<ActiveTrace>> = Mutex::new(None);
#[cfg(feature = "certification-test-authority")]
static SCOPE_SERIALIZER: Mutex<()> = Mutex::new(());

thread_local! {
    static M5_SKIP_REACH: Cell<bool> = const { Cell::new(false) };
    static M8_SKIP_COVERAGE: Cell<bool> = const { Cell::new(false) };
    static M9_FORCE_DOUBLE_FREE: Cell<bool> = const { Cell::new(false) };
}

pub fn record_physical_barrier(event: PhysicalBarrierEvent) {
    if !TRACE_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let mut guard = ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(active) = guard.as_mut() {
        if let Some(path) = &active.mirror_path
            && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path)
        {
            let _ = writeln!(f, "{}", event.to_json_line());
        }
        active.events.push(event);
    }
}

pub(crate) fn record_wal_flushed(end_lsn: Option<u64>) {
    record_physical_barrier(PhysicalBarrierEvent::WalGroupFlushed {
        end_lsn: end_lsn.unwrap_or(0),
    });
}

/// RAII serialized cross-thread barrier recorder capturing real production events
/// across caller AND Store durability worker threads as they fire.
#[cfg(feature = "certification-test-authority")]
pub struct BarrierTraceScope {
    _serial: MutexGuard<'static, ()>,
}

#[cfg(feature = "certification-test-authority")]
impl BarrierTraceScope {
    pub fn begin() -> Self {
        let serial = SCOPE_SERIALIZER.lock().unwrap_or_else(|e| e.into_inner());
        *ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveTrace {
            events: Vec::new(),
            mirror_path: None,
        });
        TRACE_ACTIVE.store(true, Ordering::Release);
        Self { _serial: serial }
    }

    pub fn begin_mirrored(path: &Path) -> Self {
        let serial = SCOPE_SERIALIZER.lock().unwrap_or_else(|e| e.into_inner());
        *ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveTrace {
            events: Vec::new(),
            mirror_path: Some(path.to_path_buf()),
        });
        TRACE_ACTIVE.store(true, Ordering::Release);
        Self { _serial: serial }
    }

    pub fn drain_events(&self) -> Vec<PhysicalBarrierEvent> {
        let mut guard = ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_mut()
            .map(|a| std::mem::take(&mut a.events))
            .unwrap_or_default()
    }

    pub fn snapshot_events(&self) -> Vec<PhysicalBarrierEvent> {
        let guard = ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|a| a.events.clone()).unwrap_or_default()
    }
}

#[cfg(feature = "certification-test-authority")]
impl Drop for BarrierTraceScope {
    fn drop(&mut self) {
        TRACE_ACTIVE.store(false, Ordering::Release);
        *ACTIVE_TRACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(feature = "certification-test-authority")]
pub fn read_mirrored_barriers(path: &Path) -> Vec<PhysicalBarrierEvent> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(PhysicalBarrierEvent::from_json_line)
        .collect()
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m5_skip_reach_projection(skip: bool) {
    M5_SKIP_REACH.with(|c| c.set(skip));
}
pub(crate) fn m5_skip_reach_projection() -> bool {
    M5_SKIP_REACH.with(Cell::get)
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m8_skip_checkpoint_coverage(skip: bool) {
    M8_SKIP_COVERAGE.with(|c| c.set(skip));
}
pub(crate) fn m8_skip_checkpoint_coverage() -> bool {
    M8_SKIP_COVERAGE.with(Cell::get)
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m9_force_resume_double_free(force: bool) {
    M9_FORCE_DOUBLE_FREE.with(|c| c.set(force));
}
pub(crate) fn m9_force_resume_double_free() -> bool {
    M9_FORCE_DOUBLE_FREE.with(Cell::get)
}

pub(crate) fn note_fence_drain(
    range: worth_store_physical_format::ExtentArenaRange,
    res: &Result<
        worth_store_physical_format::ArenaExtentFrameIdentity,
        crate::physical_runtime::cache::staging::WritebackFenceDrainDenial,
    >,
) {
    match res {
        Ok(id) => record_physical_barrier(PhysicalBarrierEvent::WritebackFenceDrained {
            arena: range.arena().get(),
            offset: range.offset(),
            length: range.length(),
            root_generation: id.generation().root_publication_generation(),
            fence_seq: id.generation().extent_fence_seq(),
        }),
        Err(
            crate::physical_runtime::cache::staging::WritebackFenceDrainDenial::WritebackInFlight {
                overlapping,
            },
        ) => record_physical_barrier(PhysicalBarrierEvent::WritebackFenceBlocked {
            arena: range.arena().get(),
            offset: range.offset(),
            length: range.length(),
            overlapping: *overlapping,
        }),
        Err(_) => {}
    }
}

pub(crate) fn note_stale_frame(
    expected: worth_store_physical_format::ArenaExtentFrameIdentity,
    res: &Result<(), crate::physical_runtime::cache::staging::PhysicalResidencyDenial>,
) {
    if *res
        == Err(
            crate::physical_runtime::cache::staging::PhysicalResidencyDenial::StaleArenaGeneration,
        )
    {
        let r = expected.range();
        record_physical_barrier(PhysicalBarrierEvent::StaleWritebackRefused {
            arena: r.arena().get(),
            offset: r.offset(),
            length: r.length(),
            attempted_root_gen: expected.generation().root_publication_generation(),
            attempted_fence_seq: expected.generation().extent_fence_seq(),
        });
    }
}

pub(crate) fn note_writeback_claim(
    claim: &crate::physical_runtime::cache::staging::PhysicalWritebackClaim,
) {
    if let Some(id) = claim.arena_identity() {
        let r = id.range();
        record_physical_barrier(PhysicalBarrierEvent::WritebackClaimed {
            arena: r.arena().get(),
            offset: r.offset(),
            length: r.length(),
            root_generation: id.generation().root_publication_generation(),
            fence_seq: id.generation().extent_fence_seq(),
        });
    }
}
