//! One plan, chosen as the program is assembled, serves a query wherever it
//! runs: a pinned page, a page kept live and a read inside an action.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthEntity, WorthIndex,
    WorthQuery,
};
use worth_query_host::{Draft, Error, Frame, Home, Pace, SnapshotRead};
use worth_query_host::{RowDelta, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::QueryPlan;

use super::fixture::{config, principal, EDITOR};

#[derive(Debug, WorthEntity)]
#[worth(name = "queue.task")]
pub struct Task {
    pub status: i64,
    pub rank: i64,
}

#[derive(WorthIndex)]
#[worth(name = "queue.by_status", on = Task, ordered(status))]
pub struct ByStatus;

#[derive(WorthIndex)]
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

#[derive(Clone, Default)]
pub struct QueueRace {
    pub found: Arc<Mutex<Vec<usize>>>,
    pub on_first: Arc<Mutex<Option<(Home<Queue>, EntityId, i64)>>>,
}

#[worth_query_host::action(name = "queue.add_task", writes(Task))]
pub fn add_task(
    d: &mut Draft<'_, Queue, AddTask>,
    status: i64,
    rank: i64,
) -> Result<EntityRef<Task>, Error> {
    d.insert(Task { status, rank })
}

#[worth_query_host::action(name = "queue.set_status", writes(Task))]
pub fn set_status(
    d: &mut Draft<'_, Queue, SetStatus>,
    task: EntityRef<Task>,
    status: i64,
) -> Result<(), Error> {
    d.set(task, Task::STATUS, status)
}

#[worth_query_host::action(name = "queue.query_and_insert", writes(Task), with = QueueRace)]
pub fn query_and_insert(
    d: &mut Draft<'_, Queue, QueryAndInsert>,
    race: &QueueRace,
) -> Result<(), Error> {
    let count = d.query(InStatus { status: 1 })?.rows().len();
    let first = {
        let mut found = race.found.lock().unwrap();
        found.push(count);
        found.len() == 1
    };
    if first {
        let trigger = race.on_first.lock().unwrap().clone();
        if let Some((home, who, status)) = trigger {
            let other = home.session(who).unwrap();
            for rank in 10..14 {
                add(&other, status, rank);
            }
        }
    }
    d.insert(Task { status: 5, rank: 0 }).map(drop)
}

#[worth_query_host::action(name = "queue.seed_range", writes(Task))]
pub fn seed_range(
    d: &mut Draft<'_, Queue, SeedRange>,
    status: i64,
    start: i64,
    end: i64,
    reverse: bool,
) -> Result<(), Error> {
    if reverse {
        for rank in (start..end).rev() {
            d.insert(Task { status, rank })?;
        }
    } else {
        for rank in start..end {
            d.insert(Task { status, rank })?;
        }
    }
    Ok(())
}

worth_program! {
    pub struct Queue;
    name: "queue.core",



    resources: [QueueRace],
    declare: [
        ByStatus, ByRank, Task,
        AddTask, SetStatus, QueryAndInsert, SeedRange,
        Waiting, InStatus, Ranked, Positive
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn queue() -> (Home<Queue>, Session<Queue>, QueueRace) {
    let race = QueueRace::default();
    let media = RamMedia::new(&RamDisk::new());
    let home = worth_query_open::HomeBuilder::<Queue>::new(media, config())
        .provide(race.clone())
        .open()
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor, race)
}

fn act<A>(session: &Session<Queue>, input: A) -> (A::Made, u8)
where
    Queue: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Queue, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    let (result, committed) = session
        .observe_publication(|session| session.act(input))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (result, committed.attempts())
}

fn add(session: &Session<Queue>, status: i64, rank: i64) -> EntityRef<Task> {
    act(session, AddTask { status, rank }).0
}

#[test]
fn a_constant_equality_in_a_filter_chooses_the_index_and_the_commits_that_wake_a_live_page() {
    let (_home, editor, _) = queue();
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
    act(
        &editor,
        SetStatus {
            task: done,
            status: 3,
        },
    );
    add(&editor, 2, 9);
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no other status wakes it");
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
    act(
        &editor,
        SetStatus {
            task: done,
            status: 1,
        },
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let Frame::Delta(changes) = live.poll().unwrap() else {
        panic!("a task began to wait");
    };
    assert!(matches!(&changes[..], [RowDelta::Enter { row, .. }] if row.entity() == done.id()));
}

/// The rows each attempt's query of status 1 found while tasks of `status`
/// are inserted inside the first, and how many attempts landed it.
fn queried_beside(status: i64) -> (Vec<usize>, u8) {
    let (home, editor, race) = queue();
    add(&editor, 1, 1);
    add(&editor, 2, 2);
    *race.on_first.lock().unwrap() = Some((home.clone(), editor.principal(), status));
    let ((), attempts) = act(&editor, QueryAndInsert {});
    let found = race.found.lock().unwrap().clone();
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
    let (_home, editor, _) = queue();
    act(
        &editor,
        SeedRange {
            status: 1,
            start: 0,
            end: 10_000,
            reverse: true,
        },
    );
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
        .provide(QueueRace::default())
        .open()
        .unwrap()
        .0;
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        act(
            &editor,
            SeedRange {
                status: 0,
                start: -1,
                end: 25,
                reverse: false,
            },
        );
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
