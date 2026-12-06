use super::{probe_exact, MultikeyPostingIndex};
use stats_alloc::{Region, StatsAlloc, INSTRUMENTED_SYSTEM};
use std::alloc::System;

mod cost;

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

trait CloneFence<Marker> {
    fn require_non_clone() {}
}
impl<T> CloneFence<()> for T {}
impl<T: Clone> CloneFence<u8> for T {}

// Adding a Clone implementation makes inference ambiguous here.
const _: fn() = <MultikeyPostingIndex<u32, u64> as CloneFence<_>>::require_non_clone;

// The allocator counters are process-global, so the measurement runs alone in
// a child test process instead of beside other tests in this binary.
#[test]
fn posting_update_allocation_across_retained_snapshots() {
    let output = worth_harness::facade::process_deadline::output(
        std::process::Command::new(std::env::current_exe().unwrap())
            .arg(
                concat!(module_path!(), "::isolated_posting_update_allocation_probe")
                    .split_once("::")
                    .unwrap()
                    .1,
            )
            .arg("--exact")
            .arg("--test-threads=1")
            .env("WORTH_POSTING_UPDATE_ALLOCATION_PROBE", "1"),
    )
    .expect("isolated posting allocation probe starts");
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{report}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        report.contains("1 passed"),
        "isolated probe ran no test:\n{report}"
    );
}

#[test]
fn isolated_posting_update_allocation_probe() {
    if std::env::var_os("WORTH_POSTING_UPDATE_ALLOCATION_PROBE").is_none() {
        return;
    }
    // Over 64 updates a tenfold corpus adds O(log n) path copies, measured at
    // about 126 KiB. Twice that still rejects copying the 10k-entry posting
    // list on each update, which costs megabytes.
    const EXTRA_PATH_COPY_BYTES: usize = 256 << 10;
    for retained in [1, 10, 100] {
        let small = measure_updates(1_000, retained);
        let large = measure_updates(10_000, retained);
        eprintln!("{retained} snapshots: {small:?} across 1k, {large:?} across 10k");
        assert!(
            4 * (large.allocations + large.reallocations)
                <= 5 * (small.allocations + small.reallocations)
        );
        assert!(
            large.bytes_allocated.saturating_sub(small.bytes_allocated) <= EXTRA_PATH_COPY_BYTES
        );
        assert!(4 * large.bytes_reallocated <= 5 * small.bytes_reallocated);
    }
}

fn measure_updates(docs: u64, retained: usize) -> stats_alloc::Stats {
    let mut index =
        MultikeyPostingIndex::rebuild((1..=docs).map(|row| (row, [(1, 4), (2, 1)].as_slice(), 20)));
    let snapshots = (0..retained)
        .map(|i| {
            let snapshot = index.edit();
            index.apply_row_delta(docs + i as u64 + 1, None, Some((&[(1, 1)], 10)));
            snapshot
        })
        .collect::<Vec<_>>();
    let measured = Region::new(ALLOCATOR);
    for row in 1..=64 {
        let mut next = index.edit();
        next.apply_row_delta(row, Some(&[(1, 4), (2, 1)]), Some((&[(1, 3), (3, 1)], 30)));
        index = next;
    }
    let stats = measured.change();
    assert_eq!(probe_exact(&index, &3).len(), 64);
    assert!(snapshots.iter().all(|old| old.key_count() == 2));
    stats
}
#[test]
#[ignore = "release-mode scaling measurement"]
fn hundred_thousand_document_posting_engine_scaling() {
    use super::{
        reopen_persisted_pages, seal_persisted_pages, top_k_bm25, AuthorityReopenContext,
        PersistedIndexReopenOutcome, PersistedMultikeyIndexStamp,
    };
    use worth_execution::MonotonicClock;

    let mut index = MultikeyPostingIndex::rebuild((1..=100_000u64).map(|row| {
        let (terms, length) = if row <= 10 {
            ([(1u32, 80u64), (2, 20)].as_slice(), 10)
        } else {
            ([(1u32, 1u64), (3, 1)].as_slice(), 300)
        };
        (row, terms, length)
    }));
    let _retained = index.edit();
    let clock = MonotonicClock::system();
    let now = || {
        clock
            .now_on_timeline()
            .expect("benchmark clock remains on its boot timeline")
    };
    let elapsed = |start| now().duration_since(start).as_nanos();
    let mut update = Vec::new();
    for row in 10_001..=11_000 {
        let start = now();
        let mut next = index.edit();
        next.apply_row_delta(row, Some(&[(1, 1), (3, 1)]), Some((&[(1, 2), (3, 1)], 250)));
        index = next;
        update.push(elapsed(start));
    }
    let stamp = PersistedMultikeyIndexStamp {
        basis_version: 2,
        branch_incarnation: 1,
        branch_lineage: [7; 32],
        domain_identity: "search".into(),
        domain_version: 1,
    };
    let context = AuthorityReopenContext {
        authoritative_data_basis: stamp.basis_version,
        expected_incarnation: stamp.branch_incarnation,
        expected_lineage: stamp.branch_lineage,
        expected_domain_identity: stamp.domain_identity.clone(),
        expected_domain_version: stamp.domain_version,
    };
    let sealed = seal_persisted_pages(&index, stamp).unwrap();
    let start = now();
    let PersistedIndexReopenOutcome::Ready(reopened) =
        reopen_persisted_pages(&context, Some(&sealed), &[])
    else {
        panic!("sealed pages were refused")
    };
    let readmit = elapsed(start);
    let mut top_k = Vec::new();
    for _ in 0..1000 {
        let start = now();
        let result = top_k_bm25(&reopened, &[1, 2], 10, |_| Ok::<_, ()>(())).unwrap();
        top_k.push(elapsed(start));
        assert_eq!(result.hits.len(), 10);
        std::hint::black_box(result);
    }
    update.sort_unstable();
    top_k.sort_unstable();
    let rss = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    eprintln!(
        "100k posting engine. update p50/p99 {} / {} ns. in-memory page readmission {} ns. top-k p50/p99 {} / {} ns. process RSS {} KiB",
        update[499], update[989], readmit, top_k[499], top_k[989],
        String::from_utf8_lossy(&rss.stdout).trim(),
    );
}
