//! Atomic settlement reads the exact prerequisite publication selected by the wave.
pub(super) mod diff;
pub(super) mod materialized;
use super::atomic_merge_court::merge;
use super::fresh_measure::ForbiddenRead;
use super::measure::MeasureEvent;
use super::program::{FootprintGraph, MeasureConfig};
use super::sizing::{Deepen, Widen, WidenAndMeasure};
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_host::facade::{
    application_entry::{WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeReceipt},
    branches::{
        BranchName, BranchRequestKey, CherryPickOptions, CherryPickParent, CommitId,
        ProposeOutcome, RefSpec,
    },
    forks::ForkSpec,
    product::WorthQueryProductBranch as Branch,
};

thread_local! {
    /// Other footprint courts keep their original settlement roster and schema law.
    pub(super) static GAUGE_SETTLEMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct GaugeSettlement;
impl GaugeSettlement {
    fn enable() -> Self {
        GAUGE_SETTLEMENT.set(true);
        Self
    }
}
impl Drop for GaugeSettlement {
    fn drop(&mut self) {
        GAUGE_SETTLEMENT.set(false);
    }
}

type Trace = Arc<Mutex<Vec<MeasureEvent>>>;

fn open(
    directory: Option<&Path>,
    trace: &Trace,
    forbidden_read: Option<ForbiddenRead>,
) -> Workshop {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_config(
        directory,
        &clock,
        MeasureConfig {
            framed_parts: true,
            settled_inputs: true,
            trace: Some(trace.clone()),
            forbidden_read,
            ..Default::default()
        },
    );
    Workshop { home, clock }
}

fn seed(session: &Session<'_>) -> WorthQueryEditEnvelopeReceipt {
    let result = session
        .batch()
        .ordered()
        .run(1_u64, |draft| {
            draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part: 1, width: 2 });
            Ok::<_, std::convert::Infallible>(())
        })
        .map(Result::unwrap)
        .unwrap();
    let WorthQueryEditEnvelopeOutcome::Committed(receipt) = result else {
        panic!("the seeded measurements commit: {result:?}");
    };
    assert_areas(session, [8, 8, 6]);
    receipt
}

fn assert_areas(session: &Session<'_>, expected: [u64; 3]) {
    assert_eq!(
        [1, 2, 3].map(|part| footprint(session, part)),
        expected.map(Some)
    );
}

fn cut(session: &Session<'_>, branch: Branch, name: &str) -> Branch {
    let branches = session.branches();
    branches
        .create_branch(
            branch,
            &BranchName::new(name).unwrap(),
            branches.observe(branch).unwrap().revision(),
        )
        .unwrap()
        .branch()
}

fn commit(session: &Session<'_>, branch: Branch) -> CommitId {
    session
        .branches()
        .merge_bases(&RefSpec::Head(branch), &RefSpec::Head(branch))
        .unwrap()[0]
}

fn assert_atomic(
    session: &Session<'_>,
    expected: [u64; 3],
    action: impl FnOnce(),
) -> serde_json::Value {
    let main = session.branch();
    let branches = session.branches();
    let checkpoint = branches
        .open_change_stream(main, None)
        .unwrap()
        .checkpoint();
    action();
    let commits = branches
        .open_change_stream(main, Some(&checkpoint))
        .unwrap()
        .commits()
        .len();
    assert_eq!(commits, 1);
    assert_areas(session, expected);
    let areas = [1, 2, 3].map(|id| footprint(session, id).unwrap());
    serde_json::json!({
        "commits": commits,
        "leaf_width": part(session, 3).width,
        "consumer_depth": part(session, 2).depth,
        "areas": areas,
    })
}

fn edit_leaf(session: &Session<'_>, width: u64) {
    session.run(Widen { part: 3, width }).unwrap();
}

#[test]
fn every_settlement_verb_publishes_chained_footprints_in_one_commit() {
    let _gauges = GaugeSettlement::enable();
    for directory in [None, Some(temp_home("settled-upstream-verbs"))] {
        let trace = Trace::default();
        let workshop = open(directory.as_deref(), &trace, None);
        let session = workshop.session();
        seed(&session);
        let mut observations = Vec::new();
        let main = session.branch();
        let branches = session.branches();
        let head = || branches.observe(main).unwrap().revision();

        let side = cut(&session, main, "reviewed-side");
        edit_leaf(&session.clone().on_branch(side), 5);
        session.run(Deepen { part: 2, depth: 4 }).unwrap();
        trace.lock().unwrap().clear();
        observations.push(assert_atomic(&session, [23, 25, 15], || {
            merge(&session, side);
        }));
        assert_eq!(
            *trace.lock().unwrap(),
            [
                MeasureEvent::Fresh(3),
                MeasureEvent::Fresh(1),
                MeasureEvent::Fresh(2)
            ]
        );
        let merged = commit(&session, main);

        observations.push(assert_atomic(&session, [8, 10, 6], || {
            branches
                .revert_commit(
                    main,
                    head(),
                    &RefSpec::Commit(merged),
                    CherryPickParent::Mainline(0),
                )
                .unwrap();
        }));
        let undone = commit(&session, main);
        observations.push(assert_atomic(&session, [23, 25, 15], || {
            branches
                .reapply_undone_merge(main, head(), &undone)
                .unwrap();
        }));

        let side = cut(&session, main, "approval-side");
        edit_leaf(&session.clone().on_branch(side), 7);
        let key = |name| BranchRequestKey::new(name).unwrap();
        let ProposeOutcome::Proposed(proposal) = branches
            .propose_merge(main, head(), side, key("propose-chain"))
            .unwrap()
        else {
            panic!("a disjoint authored change proposes")
        };
        let digest = branches.review_packet(proposal.id()).unwrap().digest();
        observations.push(assert_atomic(&session, [33, 35, 21], || {
            branches
                .approve_merge(main, &proposal, digest, head(), key("approve-chain"))
                .unwrap();
        }));

        let side = cut(&session, main, "pick-side");
        let on_side = session.clone().on_branch(side);
        cut(&session, side, "pick-parent");
        edit_leaf(&on_side, 9);
        cut(&session, side, "pick-source");
        let disclosed = RefSpec::History(on_side.branches().disclose_head(side).unwrap());
        observations.push(assert_atomic(&session, [43, 45, 27], || {
            on_side
                .branches()
                .cherry_pick(
                    main,
                    head(),
                    &disclosed,
                    CherryPickParent::Single,
                    CherryPickOptions::default(),
                )
                .unwrap();
        }));
        drop(on_side);

        let fork = branches
            .fork_environment(ForkSpec::sandbox("chained-footprints"))
            .unwrap();
        fork.session(session.principal(), &session.fresh_scope())
            .unwrap()
            .run(Widen { part: 3, width: 11 })
            .unwrap();
        let promotion = branches
            .allocate_promotion_key(&fork, main, head())
            .unwrap();
        observations.push(assert_atomic(&session, [53, 55, 33], || {
            branches
                .promote_from_fork(&fork, main, head(), promotion)
                .unwrap();
        }));
        drop(fork);
        if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
            let dir = PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let backend = if directory.is_some() {
                "directory"
            } else {
                "memory"
            };
            std::fs::write(
                dir.join(format!("settled_upstream_{backend}.json")),
                serde_json::to_vec(&observations).unwrap(),
            )
            .unwrap();
        }
        let revision = head();
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            let reopened = open(Some(&path), &Trace::default(), None);
            let session = reopened.session();
            assert_eq!(
                session
                    .branches()
                    .observe(session.branch())
                    .unwrap()
                    .revision(),
                revision
            );
            assert_areas(&session, [53, 55, 33]);
            drop(session);
            reopened.close();
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}

#[test]
fn a_clean_upstream_footprint_is_reused_without_running_its_producer() {
    let _gauges = GaugeSettlement::enable();
    let trace = Trace::default();
    let workshop = open(None, &trace, None);
    let session = workshop.session();
    seed(&session);
    let side = cut(&session, session.branch(), "consumer-only");
    session
        .clone()
        .on_branch(side)
        .run(Deepen { part: 2, depth: 4 })
        .unwrap();
    trace.lock().unwrap().clear();
    assert_atomic(&session, [8, 10, 6], || {
        let branches = session.branches();
        let main = session.branch();
        let worth_query_host::facade::branches::PreviewOutcome::Preview(preview) =
            branches.preview_merge(main, side).unwrap()
        else {
            panic!("the consumer edit is reviewable")
        };
        let outcome = branches.merge(main, side, preview.review().unwrap());
        assert!(
            outcome.is_ok(),
            "{outcome:?}, contacts {:?}",
            trace.lock().unwrap()
        );
    });
    assert_eq!(*trace.lock().unwrap(), [MeasureEvent::Fresh(2)]);
}

#[test]
fn a_swallowed_output_or_history_read_refusal_vetoes_settlement() {
    let _gauges = GaugeSettlement::enable();
    for forbidden in [
        ForbiddenRead::OpaqueOutputField,
        ForbiddenRead::HistoricalOutput(Arc::default()),
        ForbiddenRead::AbsentHistoricalOutput(Arc::default()),
        ForbiddenRead::OwnScope,
        ForbiddenRead::UnadmittedParent,
        ForbiddenRead::Predecessor,
        ForbiddenRead::Original,
    ] {
        let trace = Trace::default();
        let workshop = open(None, &trace, Some(forbidden.clone()));
        let session = workshop.session();
        let seeded = seed(&session);
        forbidden.capture_historical_footprint(seeded.receipt(), 3);
        let main = session.branch();
        let side = cut(&session, main, "unadmitted-input");
        edit_leaf(&session.clone().on_branch(side), 5);
        let branches = session.branches();
        let before = branches.observe(main).unwrap().revision();
        let Ok(ProposeOutcome::Proposed(proposal)) = branches.propose_merge(
            main,
            before,
            side,
            BranchRequestKey::new("propose-unadmitted").unwrap(),
        ) else {
            panic!("the authored change proposes")
        };
        let digest = branches.review_packet(proposal.id()).unwrap().digest();
        let outcome = branches.approve_merge(
            main,
            &proposal,
            digest,
            before,
            BranchRequestKey::new("refuse-unadmitted").unwrap(),
        );
        assert!(outcome.is_err(), "{forbidden:?} was allowed: {outcome:?}");
        assert_eq!(trace.lock().unwrap().last(), Some(&MeasureEvent::Fresh(3)));
        assert_eq!(branches.observe(main).unwrap().revision(), before);
        assert_areas(&session, [8, 8, 6]);
    }
}

#[test]
fn a_cycle_between_distinct_scopes_refuses_before_running_their_producers() {
    let _gauges = GaugeSettlement::enable();
    use super::placement_edit::LinkFrame;

    let trace = Trace::default();
    let workshop = open(None, &trace, None);
    let session = workshop.session();
    seed(&session);
    let main = session.branch();
    let side = cut(&session, main, "cyclic-side");
    let on_side = session.clone().on_branch(side);
    on_side.run(LinkFrame { part: 3, frame: 1 }).unwrap();
    assert_eq!(
        on_side
            .query(super::frame_dependency::ReadFrameSources { part: 3 })
            .unwrap()[0]
            .id,
        1
    );
    let branches = session.branches();
    let before = branches.observe(main).unwrap().revision();
    let key = |name| BranchRequestKey::new(name).unwrap();
    let ProposeOutcome::Proposed(proposal) = branches
        .propose_merge(main, before, side, key("propose-cycle"))
        .unwrap()
    else {
        panic!("the authored edit proposes")
    };
    let digest = branches.review_packet(proposal.id()).unwrap().digest();
    trace.lock().unwrap().clear();
    let outcome = branches.approve_merge(main, &proposal, digest, before, key("approve-cycle"));
    assert!(outcome.is_err(), "{outcome:?}");
    assert!(trace.lock().unwrap().is_empty());
    assert_eq!(branches.observe(main).unwrap().revision(), before);
    assert_areas(&session, [8, 8, 6]);
}
