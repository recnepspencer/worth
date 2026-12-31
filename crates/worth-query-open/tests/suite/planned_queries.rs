//! One plan, chosen as the program is assembled, serves a query wherever it
//! runs: a pinned page, a page kept live and a read inside an action.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsCommittedExt, OpsQueryPageExt};

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthManagedIndex, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Frame, Home, Pace, SnapshotRead};
use worth_query_host::{RowDelta, Run, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::QueryPlan;

use super::fixture::{config, principal, EDITOR};

#[derive(Debug, WorthEntity)]
#[worth(name = "queue.task")]
pub struct Task {
    pub status: i64,
    pub rank: i64,
}

#[derive(WorthManagedIndex)]
#[worth(name = "queue.by_status", on = Task, ordered(status))]
pub struct ByStatus;

#[derive(WorthManagedIndex)]
#[worth(name = "queue.by_rank", on = Task, ordered(rank))]
pub struct ByRank;

/// The waiting tasks: the status is a constant of the filter alone.
#[derive(WorthQuery)]
#[worth(name = "queue.waiting", from = Task, public, filter = "status == 1", select(status))]
pub struct Waiting;

#[derive(WorthQuery)]
#[worth(name = "queue.in_status", from = Task, public, select(rank))]
pub struct InStatus {
    pub status: i64,
}

#[derive(WorthQuery)]
#[worth(name = "queue.ranked", from = Task, public, order_by(rank), select(rank), limit = 20)]
pub struct Ranked;

#[derive(WorthQuery)]
#[worth(name = "queue.positive", from = Task, public, order_by(rank), select(rank), filter = "status + rank > 0")]
pub struct Positive;

#[derive(WorthAction)]
#[worth(name = "queue.edit", writes(Task))]
pub struct Edit {}

worth_program! {
    pub struct Queue;
    name: "queue.core",
    entities: [Task],
    queries: [Waiting, InStatus, Ranked, Positive],
    indexes: [ByStatus, ByRank],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn queue() -> (Home<Queue>, Session<Queue>) {
    let media = RamMedia::new(&RamDisk::new());
    let home = worth_query_open::HomeBuilder::<Queue>::new(media, config())
        .open()
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor)
}

fn edit<R>(
    session: &Session<Queue>,
    mut write: impl FnMut(&mut Draft<'_, Queue, Edit>) -> Result<R, Error>,
) -> (R, u8) {
    let (result, committed) = session
        .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .unwrap();
    (result, committed.attempts())
}

fn add(session: &Session<Queue>, status: i64, rank: i64) -> EntityRef<Task> {
    edit(session, |d| d.insert(Task { status, rank })).0
}

#[test]
fn a_constant_equality_in_a_filter_chooses_the_index_and_the_commits_that_wake_a_live_page() {
    let (_home, editor) = queue();
    let waiting = add(&editor, 1, 1);
    let done = add(&editor, 2, 2);
    let page = editor.pin().unwrap().query(Waiting).unwrap();
    assert_eq!(
        page.plan(),
        QueryPlan::Ordered {
            index: "queue.by_status"
        }
    );
    assert_eq!(page.rows().len(), 1);
    assert_eq!(page.rows()[0].entity(), waiting.id());

    let mut live = editor.live(Waiting, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(page) if page.rows().len() == 1));
    let wakes = Arc::new(AtomicU64::new(0));
    let woken = wakes.clone();
    live.on_dirty(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    edit(&editor, |d| d.set(done, Task::STATUS, 3));
    add(&editor, 2, 9);
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no other status wakes it");
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
    edit(&editor, |d| d.set(done, Task::STATUS, 1));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let Frame::Delta(changes) = live.poll().unwrap() else {
        panic!("a task began to wait");
    };
    assert!(matches!(&changes[..], [RowDelta::Enter { row, .. }] if row.entity() == done.id()));
}

/// The rows each attempt's query of status 1 found while tasks of `status`
/// are inserted inside the first, and how many attempts landed it.
fn queried_beside(status: i64) -> (Vec<usize>, u8) {
    let (home, editor) = queue();
    add(&editor, 1, 1);
    add(&editor, 2, 2);
    let other = home.session(editor.principal()).unwrap();
    let mut found = Vec::new();
    let ((), attempts) = edit(&editor, |d| {
        found.push(d.query(InStatus { status: 1 })?.rows().len());
        if found.len() == 1 {
            for rank in 10..14 {
                add(&other, status, rank);
            }
        }
        d.insert(Task { status: 5, rank: 0 }).map(drop)
    });
    (found, attempts)
}

#[test]
fn an_attempt_that_queried_one_key_lands_first_time_beside_inserts_of_another() {
    assert_eq!(queried_beside(2), (vec![1], 1));
}

#[test]
fn an_attempt_that_queried_a_key_runs_again_once_a_row_enters_it() {
    assert_eq!(queried_beside(1), (vec![1, 5], 2));
}

#[test]
fn ten_thousand_matching_rows_page_twenty_at_a_time_reading_only_each_page() {
    let (_home, editor) = queue();
    edit(&editor, |d| {
        for rank in (0..10_000).rev() {
            d.insert(Task { status: 1, rank })?;
        }
        Ok(())
    });
    let pin = editor.pin().unwrap();
    let mut page = pin.query(Ranked).unwrap();
    let mut ranks = Vec::new();
    loop {
        let read = pin.rows_projected();
        ranks.extend(
            (page.rows().iter()).map(|row| row.value(Task::RANK).unwrap().present().unwrap()),
        );
        let pages = ranks.len().div_ceil(20) as u64;
        assert!(read <= 22 * pages, "{read} rows read for {pages} pages");
        let Some(next) = page.next() else { break };
        page = pin
            .query_with(Ranked, worth_query_host::QueryOptions::After(next))
            .unwrap();
    }
    assert!(ranks.into_iter().eq(0..10_000), "every row once, in order");
}

#[test]
fn ordered_batches_stop_growing_without_changing_declared_pages() {
    use worth_query_open::QueryPolicy;
    for (growth, projected) in [(2usize, 4), (4, 6)] {
        let policy = QueryPolicy {
            default_page_size: 1u32.try_into().unwrap(),
            batch_growth_limit: growth.try_into().unwrap(),
            ..QueryPolicy::default()
        };
        let home = worth_query_open::HomeBuilder::<Queue>::new(
            RamMedia::new(&RamDisk::new()),
            config().query_policy(policy),
        )
        .open()
        .unwrap()
        .0;
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        edit(&editor, |d| {
            for rank in -1..=24 {
                d.insert(Task { status: 0, rank })?;
            }
            Ok(())
        });
        let pin = editor.pin().unwrap();
        let page = pin.query(Positive).unwrap();
        assert_eq!(
            page.plan(),
            QueryPlan::Ordered {
                index: "queue.by_rank"
            }
        );
        assert_eq!(page.rows().len(), 1);
        assert_eq!(page.rows()[0].value(Task::RANK).unwrap().present(), Some(1));
        assert_eq!(pin.rows_projected(), projected);
        let next = pin
            .query_with(
                Positive,
                worth_query_host::QueryOptions::After(page.next().unwrap()),
            )
            .unwrap();
        assert_eq!(next.rows()[0].value(Task::RANK).unwrap().present(), Some(2));
        assert_eq!(pin.query(Ranked).unwrap().rows().len(), 20);
        assert_eq!(
            pin.query_with(Positive, worth_query_host::QueryOptions::All)
                .unwrap()
                .into_rows()
                .len(),
            24
        );
    }
}
