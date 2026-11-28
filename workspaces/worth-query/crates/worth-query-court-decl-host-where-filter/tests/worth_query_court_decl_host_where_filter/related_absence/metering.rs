//! Work metering, memory exhaustion, and short-circuit fanout courts
//! for related-record absence/existence predicates.
use super::task;
use super::world::{funded_ready, funded_unlinked, install};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial;
use worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind;

fn fresh_scope() -> (WorthQueryCancellationSource, WorthQueryRequestScope) {
    let source = WorthQueryCancellationSource::new();
    let scope =
        WorthQueryRequestScope::new(None, source.token(), WorthQueryAdmissionClock::system());
    (source, scope)
}

#[test]
fn related_absence_is_metered_for_work_and_memory_exhaustion() {
    let mut tasks = Vec::new();
    let mut edges = Vec::new();
    for key in 1..=20_u64 {
        tasks.push(task(key, 1, "open", key as i64));
    }
    for key in 11..=20_u64 {
        tasks[(key - 1) as usize].status = "done".into();
    }
    tasks.push(task(21, 2, "open", 21));
    for from in 1..=10_u64 {
        for to in 11..=21_u64 {
            edges.push((from, to));
        }
    }
    let host = install(&tasks, &edges);
    let (_source, scope) = fresh_scope();

    let (rows, work_units) = funded_ready(&host, &scope, 64 * 1024 * 1024, 1 << 24, 1)
        .expect("generous budget succeeds");
    assert!(rows.is_empty());
    assert!(
        work_units > 100,
        "related narrowing must charge work: {work_units}"
    );

    let (mut lo, mut hi) = (1_u64, 1 << 24);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match funded_ready(&host, &scope, 64 * 1024 * 1024, mid, 1) {
            Ok(_) => hi = mid,
            Err(_) => lo = mid + 1,
        }
    }
    match funded_ready(&host, &scope, 64 * 1024 * 1024, lo - 1, 1).map_err(|e| *e) {
        Err(WorthQueryApplicationRequestQueryDenial::Execution(denial)) => {
            assert!(
                matches!(
                    denial.kind(),
                    WorthQueryApplicationOneShotDenialKind::ExecutionRequest(_)
                        | WorthQueryApplicationOneShotDenialKind::WorkLimitExceeded
                ),
                "unexpected denial kind: {denial:?}"
            );
        }
        other => panic!("one work unit short must refuse typed: {other:?}"),
    }

    // Memory exhaustion: with 25 tasks x 35 edges (875 edges), related-predicate
    // edge & memo memory exceeds principal-resolution overhead, so (mem_lo - 1)
    // refuses inside query execution itself.
    let mut wide_tasks = Vec::new();
    let mut wide_edges = Vec::new();
    for key in 1..=25_u64 {
        wide_tasks.push(task(key, 1, "open", key as i64));
    }
    for key in 26..=59_u64 {
        wide_tasks.push(task(key, 1, "done", key as i64));
    }
    wide_tasks.push(task(60, 2, "open", 60));
    for from in 1..=25_u64 {
        for to in 26..=60_u64 {
            wide_edges.push((from, to));
        }
    }
    let wide_host = install(&wide_tasks, &wide_edges);
    let (mut mem_lo, mut mem_hi) = (4096_u64, 64 * 1024 * 1024);
    while mem_lo < mem_hi {
        let mid = mem_lo + (mem_hi - mem_lo) / 2;
        match funded_ready(&wide_host, &scope, mid, 1 << 24, 1) {
            Ok(_) => mem_hi = mid,
            Err(_) => mem_lo = mid + 1,
        }
    }
    assert!(
        mem_lo > 24 * 1024,
        "related narrowing over 875 edges must reserve measurable memory: {mem_lo}"
    );
    match funded_ready(&wide_host, &scope, mem_lo - 1, 1 << 24, 1).map_err(|e| *e) {
        Err(WorthQueryApplicationRequestQueryDenial::Execution(_)) => {}
        other => panic!("one byte short of minimal memory must refuse inside execution: {other:?}"),
    }
}

fn fanout_host(fanout: u64) -> super::world::Host {
    let mut tasks = Vec::with_capacity((fanout + 1) as usize);
    let mut edges = Vec::with_capacity(fanout as usize);
    tasks.push(task(1, 1, "open", 1));
    for key in 2..=(fanout + 1) {
        tasks.push(task(key, 2, "done", key as i64));
        edges.push((1, key));
    }
    install(&tasks, &edges)
}

#[test]
fn unfiltered_anti_join_only_needs_the_first_live_edge() {
    let (_source, scope) = fresh_scope();
    let empty = fanout_host(0);
    let (rows, _) = funded_unlinked(&empty, &scope, 64 * 1024 * 1024, 1 << 22, 1)
        .expect("no live edge admits the root");
    assert_eq!(rows, [1]);

    let one = fanout_host(1);
    let (rows, one_edge_work) = funded_unlinked(&one, &scope, 64 * 1024 * 1024, 1 << 22, 1)
        .expect("one live edge excludes the root");
    assert!(rows.is_empty());

    let wide = fanout_host(800);
    let (rows, wide_work) = funded_unlinked(&wide, &scope, 64 * 1024 * 1024, 1 << 22, 1)
        .expect("additional live edges cannot change the verdict");
    assert!(rows.is_empty());
    assert!(
        wide_work <= one_edge_work + 400,
        "unfiltered existence may pay for adjacency navigation but must avoid a full scan: {one_edge_work} vs {wide_work}"
    );
}
