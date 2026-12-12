//! A sampled live query reports each poll from the poll before it, so the
//! wake that scheduled a poll is in that poll's report.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_devtools::{LiveFrame, LiveReport, LiveWork, Panel, SampledLive};
use worth_query_decl::{EntityRef, WorthQuery};
use worth_query_host::{
    Ability, Acted, Grant, GrantTarget, Pace, Paged, QueryPlan, Rights, Run, Session, TickSpan,
    MAIN,
};

use super::fixture::contractor;
use super::inspection::{insert, trace, AtX, Row, Rows, Trace, Write};

fn poll<Q: WorthQuery, F: Paged>(live: &mut SampledLive<Trace, Q, F>) -> LiveReport {
    live.poll().expect("page poll").1
}

fn shown(report: &LiveReport) -> String {
    Panel::html(&[report.panel()])
}

fn change(writer: &Session<Trace>, id: EntityRef<Row>, value: i64) {
    writer
        .act::<Write, _>(Run::Fresh, writer.principal(), None, |draft| {
            draft.set(id, Row::X, value)
        })
        .and_then(Acted::executed)
        .expect("edits x");
}

/// An application's page, polled only when a wake scheduled it.
fn scheduled(reader: &Session<Trace>) -> (SampledLive<Trace, Rows>, Arc<AtomicBool>) {
    let live = reader.live(Rows, Pace::immediate()).expect("page");
    let due = Arc::new(AtomicBool::new(false));
    let wake = due.clone();
    live.on_dirty(move || wake.store(true, Ordering::SeqCst))
        .expect("wake callback");
    let mut page = SampledLive::new(live);
    poll(&mut page);
    (page, due)
}

#[test]
fn the_wake_that_schedules_a_poll_is_in_its_report_and_in_no_other() {
    let (_home, writer) = trace();
    let (mut page, due) = scheduled(&writer);
    for value in [1, 2] {
        insert(&writer, value);
        assert!(
            due.swap(false, Ordering::SeqCst),
            "the commit woke the page"
        );
        let report = poll(&mut page);
        assert_eq!((report.wakes_delivered, report.evaluations), (1, 1));
        assert!(shown(&report).contains("wakes delivered</td><td>1"));
        assert_eq!(poll(&mut page).wakes_delivered, 0);
    }
}

#[test]
fn a_refused_poll_takes_its_wakes_with_it() {
    let (home, writer) = trace();
    let reader = contractor(&home);
    let (mut page, due) = scheduled(&reader);
    insert(&writer, 1);
    let (governance, main) = (home.governance(), GrantTarget::Branch(MAIN));
    let enter = governance.grant_id(b"contractor@main");
    governance.revoke(main, enter).expect("revokes");
    assert!(page.poll().is_err(), "the branch may not be entered");
    due.store(false, Ordering::SeqCst);
    let rights = Rights::of(&[Ability::Enter]);
    let restored = Grant::allow(enter, reader.principal(), rights, main);
    governance.grant(&restored).expect("grants");
    assert!(
        due.load(Ordering::SeqCst),
        "the restored right woke the page"
    );
    let report = poll(&mut page);
    assert_eq!(
        (report.wakes_delivered, report.evaluations),
        (1, 1),
        "only what followed the refusal"
    );
    assert!(matches!(
        report.frame,
        LiveFrame::PageDelta { enters: 1, .. }
    ));
}

#[test]
fn a_poll_that_follows_its_session_counts_no_wake_of_the_branch_it_left() {
    let (_home, writer) = trace();
    let review = writer.branches().create("review").expect("a branch");
    let (mut page, due) = scheduled(&writer);
    insert(&writer, 1);
    assert!(due.load(Ordering::SeqCst), "main's commit woke the page");
    writer.branches().switch(review).expect("switches");
    let moved = poll(&mut page);
    assert_eq!((moved.wakes_delivered, moved.evaluations), (0, 1));
    insert(&writer, 2);
    assert_eq!(poll(&mut page).wakes_delivered, 1);
}

#[test]
fn idle_quiet_drops_rebuild_work_but_evaluated_quiet_keeps_its_own() {
    let (_home, writer) = trace();
    for value in [1, 2, 3] {
        insert(&writer, value);
    }
    let last = insert(&writer, 4);
    let mut page = SampledLive::new(writer.live(Rows, Pace::immediate()).expect("page"));
    let reset = poll(&mut page);
    assert_eq!(
        reset.frame,
        LiveFrame::PageReset {
            rows: 2,
            plan: QueryPlan::Scan
        }
    );
    assert_eq!(reset.evaluations, 1);
    assert_eq!(
        reset.work,
        Some(LiveWork {
            last_rows_touched: 4,
            last_buckets_touched: 0,
            fold_work: 0,
            used_bulk_rebuild: true,
        })
    );
    let html = shown(&reset);
    assert!(html.contains("page plan at reset</td><td>Scan"));
    let idle = poll(&mut page);
    assert_eq!(idle.frame, LiveFrame::Quiet);
    assert_eq!((idle.evaluations, idle.work), (0, None));
    let html = shown(&idle);
    assert!(!html.contains("rebuild") && !html.contains("plan"));
    change(&writer, last, 5);
    let quiet = poll(&mut page);
    assert_eq!(quiet.frame, LiveFrame::Quiet);
    assert_eq!(quiet.evaluations, 1);
    let work = quiet.work.expect("evaluated");
    assert_eq!(work.last_rows_touched, 1);
    assert!(!work.used_bulk_rebuild);
    assert!(shown(&quiet).contains("last rows touched</td><td>1"));
}

#[test]
fn debounced_pending_counts_the_wake_without_repeating_work_or_plan() {
    let (_home, writer) = trace();
    insert(&writer, 7);
    let pace = Pace::debounce(TickSpan::new(1_000_000).expect("span"));
    let live = writer.live(AtX { x: 7 }, pace).expect("page");
    live.on_dirty(|| {}).expect("wake callback");
    let mut page = SampledLive::new(live);
    let reset = poll(&mut page);
    assert_eq!(
        reset.frame,
        LiveFrame::PageReset {
            rows: 1,
            plan: QueryPlan::Ordered {
                index: "trace.by_x"
            },
        }
    );
    assert!(shown(&reset).contains("Ordered: trace.by_x"));
    insert(&writer, 7);
    let report = poll(&mut page);
    assert_eq!(
        report,
        LiveReport {
            wakes_delivered: 1,
            evaluations: 0,
            work: None,
            frame: LiveFrame::Pending,
        }
    );
    let html = shown(&report);
    assert!(html.contains("Pending") && !html.contains("touched") && !html.contains("plan"));
    assert_eq!(poll(&mut page).wakes_delivered, 0);
}

#[test]
fn off_page_fold_change_delivers_a_delta_without_inventing_rows() {
    let (_home, writer) = trace();
    insert(&writer, 1);
    insert(&writer, 2);
    let last = insert(&writer, 3);
    let live = writer.live(Rows, Pace::immediate()).expect("page");
    let mut page = SampledLive::new(live.fold(Row::X));
    poll(&mut page);
    let prior = page.live().folded().expect("initial fold");
    change(&writer, last, 4);
    let report = poll(&mut page);
    assert_ne!(page.live().folded().expect("new fold"), prior);
    assert_eq!(
        report.frame,
        LiveFrame::PageDelta {
            enters: 0,
            updates: 0,
            leaves: 0,
            patched_fields: 0,
        }
    );
    let work = report.work.expect("fold work");
    assert!(work.fold_work > 0);
    assert_eq!(work.fold_work, page.live().stats().fold_work);
}

#[test]
fn retained_rows_sum_every_patched_slot_and_replacements_count_separately() {
    let (_home, writer) = trace();
    let first = insert(&writer, 10);
    let second = insert(&writer, 20);
    let mut page = SampledLive::new(writer.live(Rows, Pace::immediate()).expect("page"));
    poll(&mut page);
    change(&writer, first, 11);
    change(&writer, second, 21);
    let report = poll(&mut page);
    assert_eq!(
        report.frame,
        LiveFrame::PageDelta {
            enters: 0,
            updates: 2,
            leaves: 0,
            patched_fields: 6,
        }
    );
    let html = shown(&report);
    assert!(html.contains("patched fields</td><td>6") && !html.contains("plan"));
    insert(&writer, 1);
    assert_eq!(
        poll(&mut page).frame,
        LiveFrame::PageDelta {
            enters: 1,
            updates: 0,
            leaves: 1,
            patched_fields: 0,
        }
    );
}

#[test]
fn grouped_frames_count_buckets_not_rows_and_distinguish_removes() {
    let (_home, writer) = trace();
    insert(&writer, 1);
    insert(&writer, 1);
    let last = insert(&writer, 2);
    let live = writer.live(Rows, Pace::immediate()).expect("page");
    let mut groups = SampledLive::new(live.group_by(Row::X).fold(Row::Y));
    let mut sample = || groups.poll_groups().expect("group poll").1;
    let reset = sample();
    assert_eq!(reset.frame, LiveFrame::GroupReset { buckets: 2 });
    assert!(!shown(&reset).contains("plan"));
    assert_eq!(sample().work, None);
    change(&writer, last, 1);
    insert(&writer, 3);
    let report = sample();
    assert_eq!(
        report.frame,
        LiveFrame::GroupDelta {
            upserts: 2,
            removes: 1
        }
    );
    assert_eq!(report.work.expect("buckets").last_buckets_touched, 3);
    let html = shown(&report);
    assert!(html.contains("bucket upserts</td><td>2") && html.contains("bucket removes</td><td>1"));
}
