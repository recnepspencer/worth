//! WORTH CAD and Semantic Git consumer acceptance (`milestone-4.md` §10): large
//! tessellation, STEP and dataset blobs stream through Store's bounded
//! `ValueReader` windows with no whole-value heap spike, and concurrent readers
//! beyond the in-flight fill ceiling refuse with a typed error.
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use tracking_allocator::{
    AllocationGroupId, AllocationGroupToken, AllocationRegistry, AllocationTracker,
};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;
use worth_relational_storage::internal_port::storage::data::RelationalStorageUnavailableCause;
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::{
    open_value_reader, ValueLocator, ValueReadError,
};
use worth_relational_storage::internal_port::storage::residency::working_set::WorkingSetAccountant;

#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();

static ACTIVE_GROUP: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

/// Live heap bytes allocated inside the measured allocation group.
struct PeakHeap;

impl AllocationTracker for PeakHeap {
    fn allocated(&self, _: usize, size: usize, _: usize, group: AllocationGroupId) {
        if ACTIVE_GROUP.load(Ordering::Acquire) == group.as_usize().get() {
            let live = LIVE.fetch_add(size as isize, Ordering::AcqRel) + size as isize;
            PEAK.fetch_max(live, Ordering::AcqRel);
        }
    }
    fn deallocated(
        &self,
        _: usize,
        size: usize,
        _: usize,
        src: AllocationGroupId,
        _: AllocationGroupId,
    ) {
        if ACTIVE_GROUP.load(Ordering::Acquire) == src.as_usize().get() {
            LIVE.fetch_sub(size as isize, Ordering::AcqRel);
        }
    }
}

fn peak_heap_during<R>(body: impl FnOnce() -> R) -> (isize, R) {
    AllocationRegistry::set_global_tracker(PeakHeap).expect("install allocation tracker");
    AllocationRegistry::enable_tracking();
    let mut token = AllocationGroupToken::register().expect("register allocation group");
    ACTIVE_GROUP.store(token.id().as_usize().get(), Ordering::Release);
    let guard = token.enter();
    let result = body();
    drop(guard);
    ACTIVE_GROUP.store(0, Ordering::Release);
    (PEAK.load(Ordering::Acquire), result)
}

/// Committed members holding blobs, read by byte range.
#[derive(Default)]
struct BlobMembers(Vec<(RelationalDurableMemberLocator, Vec<u8>)>);

impl BlobMembers {
    fn admit(&mut self, blob: Vec<u8>) -> ValueLocator {
        let digest: [u8; 32] = Sha256::digest(&blob).into();
        let member = RelationalDurableMemberLocator {
            sha256: digest,
            length: blob.len() as u64,
        };
        self.0.push((member, blob));
        ValueLocator {
            member,
            offset: 0,
            length: member.length,
            value_sha256: digest,
        }
    }
}

impl ChunkMemberSource for BlobMembers {
    fn read_range(
        &self,
        member: RelationalDurableMemberLocator,
        offset: u64,
        target: &mut [u8],
    ) -> Result<usize, RelationalStorageUnavailableCause> {
        let (_, bytes) = self
            .0
            .iter()
            .find(|(locator, _)| *locator == member)
            .ok_or(RelationalStorageUnavailableCause::MissingMember)?;
        let tail = &bytes[offset as usize..];
        let count = tail.len().min(target.len());
        target[..count].copy_from_slice(&tail[..count]);
        Ok(count)
    }
}

#[test]
fn large_blobs_stream_in_bounded_windows_without_whole_value_heap_spike() {
    let budget = ResidencyBudget {
        head_working_set_bytes: 2 * 1024 * 1024,
        historical_working_set_bytes: 512 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 32 * 1024,
    };
    let window = u64::from(budget.streaming_window_bytes);
    let mut members = BlobMembers::default();
    let tessellation: Vec<u8> = (0..4 * 1024 * 1024 + 13)
        .map(|i| (i * 7 % 251) as u8)
        .collect();
    let step_file: Vec<u8> = (0..1024 * 1024 + 5).map(|i| (i * 13 % 241) as u8).collect();
    let expected = [Sha256::digest(&tessellation), Sha256::digest(&step_file)];
    let locators = [members.admit(tessellation), members.admit(step_file)];
    let accountant = WorkingSetAccountant::new(budget);

    let (peak_heap, streamed) = peak_heap_during(|| {
        locators.map(|locator| {
            let mut reader = open_value_reader(&accountant, &members, locator).unwrap();
            assert_eq!(reader.window_bytes() as u64, window);
            let mut digest = Sha256::new();
            while let Some(slice) = reader.next_window().unwrap() {
                assert!(slice.len() as u64 <= window);
                assert_eq!(accountant.pressure().in_flight_fill_bytes, window);
                digest.update(slice);
            }
            digest.finalize()
        })
    });
    assert_eq!(
        streamed, expected,
        "streamed blobs are byte-exact and digest-verified"
    );
    assert!(
        (peak_heap as u64) < 4 * window,
        "a 4 MiB blob must stream without allocating the whole value: peak {peak_heap} B, window {window} B"
    );
    assert_eq!(
        accountant.pressure().in_flight_fill_bytes,
        0,
        "windows release their fill charge"
    );

    // Readers beyond the in-flight fill ceiling refuse with a typed error, then recover.
    let held: Vec<_> = (0..budget.max_in_flight_fill_bytes / window)
        .map(|_| open_value_reader(&accountant, &members, locators[0]).unwrap())
        .collect();
    assert!(matches!(
        open_value_reader(&accountant, &members, locators[1]).err(),
        Some(ValueReadError::MemoryExhausted { .. })
    ));
    drop(held);
    assert!(open_value_reader(&accountant, &members, locators[1]).is_ok());
}
