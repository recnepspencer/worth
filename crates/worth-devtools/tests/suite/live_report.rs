//! Reports summarize one real poll without driving the query themselves.

use worth_devtools::{DevToolsDock, LiveFrame, LiveReport, LiveWork, TransactionTapConfig};
use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Frame, Live, Pace, Run, Session, TickSpan};
use worth_query_ops::{LiveStats, OpsLiveExt, OpsLiveGroupExt, QueryPlan};

use super::inspection::{insert, trace, AtX, Row, Rows, Trace, Write};

fn poll<Q: WorthQuery>(live: &mut Live<Trace, Q>) -> LiveReport {
    let before = live.stats();
    let frame = live.poll().expect("page poll");
    LiveReport::from_frame(before, live.stats(), &frame).expect("monotone counters")
}

fn change(writer: &Session<Trace>, id: EntityRef<Row>, value: i64) {
    writer
        .act(Run::fresh(writer.principal(), Write {}), |draft, _| {
            draft.set(id, Row::X, value)
        })
        .and_then(Acted::executed)
        .expect("edits x");
}

#[test]
fn idle_quiet_drops_rebuild_work_but_evaluated_quiet_keeps_its_own() {
    let (_home, writer) = trace();
    for value in [1, 2, 3] {
        insert(&writer, value);
    }
    let last = insert(&writer, 4);
    let mut page = writer.live(Rows, Pace::immediate()).expect("page");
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
    let html = DevToolsDock::<Trace>::render_live(&reset);
    assert!(html.contains("page plan at reset</td><td>Scan"));
    let idle = poll(&mut page);
    assert_eq!(idle.frame, LiveFrame::Quiet);
    assert_eq!((idle.evaluations, idle.work), (0, None));
    let html = DevToolsDock::<Trace>::render_live(&idle);
    assert!(!html.contains("rebuild") && !html.contains("plan"));
    change(&writer, last, 5);
    let quiet = poll(&mut page);
    assert_eq!(quiet.frame, LiveFrame::Quiet);
    assert_eq!(quiet.evaluations, 1);
    let work = quiet.work.expect("evaluated");
    assert_eq!(work.last_rows_touched, 1);
    assert!(!work.used_bulk_rebuild);
    assert!(DevToolsDock::<Trace>::render_live(&quiet).contains("last rows touched</td><td>1"));
}

#[test]
fn debounced_pending_counts_the_wake_without_repeating_work_or_plan() {
    let (_home, writer) = trace();
    insert(&writer, 7);
    let pace = Pace::debounce(TickSpan::new(1_000_000).expect("span"));
    let mut page = writer.live(AtX { x: 7 }, pace).expect("page");
    page.on_dirty(|| {}).expect("wake callback");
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
    assert!(DevToolsDock::<Trace>::render_live(&reset).contains("Ordered: trace.by_x"));
    let before = page.stats();
    insert(&writer, 7);
    let frame = page.poll().expect("poll");
    let report = LiveReport::from_frame(before, page.stats(), &frame).expect("report");
    assert_eq!(
        report,
        LiveReport {
            wakes_delivered: 1,
            evaluations: 0,
            work: None,
            frame: LiveFrame::Pending,
        }
    );
    let html = DevToolsDock::<Trace>::render_live(&report);
    assert!(html.contains("Pending") && !html.contains("touched") && !html.contains("plan"));
    assert_eq!(poll(&mut page).wakes_delivered, 0);
}

#[test]
fn off_page_fold_change_delivers_a_delta_without_inventing_rows() {
    let (_home, writer) = trace();
    insert(&writer, 1);
    insert(&writer, 2);
    let last = insert(&writer, 3);
    let mut page = writer
        .live(Rows, Pace::immediate())
        .expect("page")
        .with_fold(Row::X);
    poll(&mut page);
    let prior = page.folded().expect("initial fold");
    change(&writer, last, 4);
    let report = poll(&mut page);
    assert_ne!(page.folded().expect("new fold"), prior);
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
    assert_eq!(work.fold_work, page.stats().fold_work);
}

#[test]
fn retained_rows_sum_every_patched_slot_and_replacements_count_separately() {
    let (_home, writer) = trace();
    let first = insert(&writer, 10);
    let second = insert(&writer, 20);
    let mut page = writer.live(Rows, Pace::immediate()).expect("page");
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
    let html = DevToolsDock::<Trace>::render_live(&report);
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
    let mut groups = writer
        .live(Rows, Pace::immediate())
        .expect("page")
        .grouped(Row::X, Row::Y);
    let mut sample = || {
        let before = groups.stats();
        let frame = groups.poll().expect("group poll");
        LiveReport::from_groups(before, groups.stats(), &frame).expect("report")
    };
    let reset = sample();
    assert_eq!(reset.frame, LiveFrame::GroupReset { buckets: 2 });
    assert!(!DevToolsDock::<Trace>::render_live(&reset).contains("plan"));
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
    let html = DevToolsDock::<Trace>::render_live(&report);
    assert!(html.contains("bucket upserts</td><td>2") && html.contains("bucket removes</td><td>1"));
}

#[test]
fn either_counter_regressing_refuses_both_report_kinds() {
    let before = LiveStats {
        evaluations: 3,
        wakes_delivered: 5,
        ..LiveStats::default()
    };
    for after in [
        LiveStats {
            evaluations: 2,
            ..before
        },
        LiveStats {
            wakes_delivered: 4,
            ..before
        },
    ] {
        assert_eq!(
            LiveReport::from_frame::<()>(before, after, &Frame::Quiet),
            None
        );
        assert_eq!(
            LiveReport::from_groups::<()>(before, after, &Frame::Quiet),
            None
        );
    }
}

#[test]
fn repeated_render_neither_polls_nor_reads_storage_nor_alters_the_dock() {
    let (home, writer) = trace();
    insert(&writer, 1);
    let mut dock = DevToolsDock::attach(&home, TransactionTapConfig::new(), || {}).expect("dock");
    dock.refresh(&writer).expect("refresh");
    let mut live = writer.live(Rows, Pace::immediate()).expect("page");
    let report = poll(&mut live);
    insert(&writer, 2);
    let model = dock.model().to_json();
    let stats = live.stats();
    let holders = worth_query_ops::OpsHome::new(&home)
        .census()
        .expect("census")
        .live_subscriptions;
    let media = worth_query_ops::OpsHome::new(&home).media_counters();
    let html = DevToolsDock::<Trace>::render_live(&report);
    assert_eq!(html, DevToolsDock::<Trace>::render_live(&report));
    assert_eq!(media, worth_query_ops::OpsHome::new(&home).media_counters());
    assert_eq!(stats, live.stats());
    assert_eq!(
        holders,
        worth_query_ops::OpsHome::new(&home)
            .census()
            .expect("census")
            .live_subscriptions
    );
    assert_eq!(model, dock.model().to_json());
    assert!(matches!(
        poll(&mut live).frame,
        LiveFrame::PageDelta { enters: 1, .. }
    ));
}
