//! Preview isolation, live observation and explicit branch retirement.
use worth_foundational::facade::CanonicalDate;
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use worth_query_host::facade::WorthQueryHomeRetirement;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_installation::ApplicationBuildIdentity, PreviewMode, WorthQueryApplicationHome,
    WorthQueryHomeConfig, WorthQueryHomeOpenDisposition,
};

use super::actions::{RescheduleTask, SetTaskState};
use super::program::{owner, seed, DaymarkHome, DaymarkRuntime};
use super::queries::ReadTaskDetails;

#[test]
fn target_dx_3_memory_home_preview_discard_and_close_branch() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Created
    );

    {
        let me = owner(&home, &clock);
        let session = home.session(&me);
        let scope = session.fresh_scope();
        let request = session.request(&scope);
        let Ok(description) = request
            .mutate(SetTaskState {
                task: 1,
                state: "DONE".to_owned(),
            })
            .without_source()
            .idempotency_owned(1_u64)
        else {
            panic!("capture the original mutation and key");
        };
        let retained = session
            .retain_action::<_, super::program::SetTaskStateAction>(description)
            .unwrap_or_else(|(_, denial)| panic!("retain the installed action: {denial}"));
        let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Completed(
            done,
        ) = retained.advance(&request)
        else {
            panic!("the retained action must complete");
        };
        assert!(done.close(&request).is_ok());
        assert_eq!(
            session.query(ReadTaskDetails { task: 1 }).unwrap()[0].state,
            "DONE"
        );

        let discarded = session.workspace().begin_gesture("Discard-Me").unwrap();
        assert!(discarded.product_ref().unwrap().is_none());
        let _ = discarded
            .select_workspace_target()
            .run(RescheduleTask {
                task: 3,
                due_date: Some(CanonicalDate::parse_iso("2026-12-15").unwrap()),
            })
            .unwrap();
        let receipt = discarded.cancel().unwrap();
        assert!(receipt.retired_component_count() >= 1);
        let main_row = home
            .session(&me)
            .query(ReadTaskDetails { task: 3 })
            .unwrap();
        assert_eq!(
            main_row[0].due_date,
            Some(CanonicalDate::parse_iso("2026-11-29").unwrap())
        );

        let adopted = home
            .fork_preview("Adopt-Me", PreviewMode::RelationalOnly)
            .unwrap();
        let _ = home
            .session(&me)
            .on_branch(adopted.branch().unwrap())
            .run(RescheduleTask {
                task: 3,
                due_date: Some(CanonicalDate::parse_iso("2026-12-20").unwrap()),
            })
            .unwrap();
        let previous = home.adopt_preview(adopted).unwrap();
        let closed_prev = home.branches().close_branch(previous).unwrap();
        assert_eq!(closed_prev.product_branch(), previous);
        let after = home
            .session(&me)
            .query(ReadTaskDetails { task: 3 })
            .unwrap();
        assert_eq!(
            after[0].due_date,
            Some(CanonicalDate::parse_iso("2026-12-20").unwrap())
        );
    }
    drop(home);
}

#[test]
fn memory_home_closes_directly_and_after_a_query_admission_refusal() {
    use worth_query_host::facade::{
        WorthQueryApplicationHomeClosePhase, WorthQueryApplicationHomeCloseReport,
        WorthQueryHomeClosePolicyRefused, WorthQueryHomeRetirementDenialCause,
        WorthQueryHomeRetirementStop, DEFAULT_HOST_EXECUTION_POLICY,
    };
    let clock = WorthQueryAdmissionClock::system();
    let policy = DEFAULT_HOST_EXECUTION_POLICY;
    let home = open_memory(&clock);
    let closed = home.close_with(policy).expect("one Memory close");
    assert!(matches!(
        closed.outcome(),
        WorthQueryApplicationHomeCloseReport::Memory(_)
    ));
    closed.reclaim();

    let home = open_memory(&clock);
    let blocker = home.runtime().clone();
    let refusal = match home.close_with(policy) {
        Err(WorthQueryHomeClosePolicyRefused::Close(refusal)) => refusal,
        _ => panic!("the external alias blocks Query close"),
    };
    drop(blocker);
    refusal
        .try_close_with_policy(policy)
        .expect("one retry closes Memory")
        .reclaim();

    let home = open_memory(&clock);
    let blocker = home.runtime().clone();
    let Err((retirement, WorthQueryHomeRetirementStop::Close { phase, cause })) =
        WorthQueryHomeRetirement::new(home).try_retire(policy)
    else {
        panic!("retirement must retain the exact Query admission stop");
    };
    assert_eq!(phase, WorthQueryApplicationHomeClosePhase::QueryAdmission);
    let WorthQueryHomeRetirementDenialCause::Query(cause) = cause else {
        panic!("the stopped owner is Query");
    };
    assert!(matches!(
        *cause,
        worth_query_host::facade::primary_graph::WorthQueryHomeRetirementDenial::Busy(
            worth_query_host::facade::primary_graph::WorthQueryHomeRetirementOwner::ProgramRuntime
        )
    ));
    drop(blocker);
    assert!(retirement.try_retire(policy).is_ok());
}

fn open_memory(clock: &WorthQueryAdmissionClock) -> DaymarkHome {
    let build = ApplicationBuildIdentity::parse("5a5a5a5a-5a5a-5a5a-5a5a-5a5a5a5a5a5a").unwrap();
    WorthQueryApplicationHome::open_memory(
        WorthQueryHomeConfig::new(build, (DaymarkRuntime::new(),))
            .with_clock(clock.clone())
            .with_initial_state(|_, graph, installed| seed(graph, installed)),
    )
    .expect("open_memory succeeds")
}

#[test]
fn retiring_preview_keeps_its_inactive_observer_during_cleanup_retry() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let principal = owner(&home, &clock);
    let preview = home
        .fork_preview("pinned", PreviewMode::RelationalOnly)
        .unwrap();
    let branch = preview.branch().unwrap();
    let observer = preview.bridge_handle(&home).unwrap().liveness_observer();
    let session = home.session(&principal).on_branch(branch);
    let pin = session.pin_snapshot().unwrap();

    let failure = preview.discard(&home).unwrap_err();
    let (preview, denial) = failure.into_parts();
    assert!(matches!(
        denial,
        worth_query_host::facade::WorthQueryPreviewDiscardDenial::Close(
            worth_query_host::facade::product::WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(_)
        )
    ));
    assert!(observer.admit_active_session().is_none());
    assert_eq!(
        preview.bridge_handle(&home).unwrap().liveness_observer(),
        observer
    );

    drop(pin);
    let receipt = preview.discard(&home).unwrap();
    assert_eq!(receipt.product_branch(), branch);
    assert_eq!(receipt.retired_component_count(), 1);
    assert!(observer.admit_active_session().is_none());
}

#[test]
fn preview_modes_isolate_components_and_release_live_observation() {
    use super::queries::LiveReadyTasks;
    use worth_query_host::facade::WorthQueryPreviewAdoptDenial;

    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let session = home.session(owner(&home, &clock));
    let main = home.active_branch();
    let original = session.pin_snapshot().unwrap().selected_commit().clone();
    let read = ReadTaskDetails { task: 3 };
    let baseline = session.query(read.clone()).unwrap();
    let overlay = home
        .fork_preview("source", PreviewMode::ReadOverlay)
        .unwrap();
    let source = overlay.bridge_handle(&home).unwrap().branches().clone();
    overlay.discard(&home).unwrap();

    for (mode, relational, signal) in [
        (PreviewMode::RelationalOnly, true, false),
        (PreviewMode::SignalOnly, false, true),
        (PreviewMode::Both, true, true),
        (PreviewMode::ReadOverlay, false, false),
    ] {
        let preview = session.fork_preview("what-if", mode).unwrap();
        let handle = session.preview_handle(&preview).unwrap();
        assert_eq!(
            handle.branches().relational() != source.relational(),
            relational
        );
        assert_eq!(handle.branches().signal() != source.signal(), signal);
        let liveness = handle.liveness_observer();
        assert!(liveness.admit_active_session().is_some());
        let candidate = preview.branch();
        assert_eq!(candidate.is_some(), relational);
        let mut live = session
            .subscribe_preview(
                &preview,
                LiveReadyTasks {
                    project: 1,
                    priority: None,
                    due_before: None,
                },
            )
            .unwrap();
        assert!(live.current().is_some());
        if let Some(candidate) = candidate {
            session
                .clone()
                .on_branch(candidate)
                .run(RescheduleTask {
                    task: 3,
                    due_date: Some(CanonicalDate::parse_iso("2027-01-10").unwrap()),
                })
                .unwrap();
        }
        let pinned_main = session.pin_snapshot().unwrap();
        assert_eq!(pinned_main.query(read.clone()).unwrap(), baseline);
        assert_eq!(pinned_main.selected_commit(), &original);
        drop(pinned_main);
        if relational {
            assert!(live.refresh(&session).unwrap().is_some());
        }
        let preview = if mode == PreviewMode::ReadOverlay {
            let (preview, denial) = home.adopt_preview(preview).unwrap_err().into_parts();
            assert!(matches!(denial, WorthQueryPreviewAdoptDenial::ReadOverlay));
            preview
        } else {
            preview
        };
        let receipt = match preview.discard(&home) {
            Ok(receipt) => receipt,
            Err(failure) => {
                assert!(matches!(
                    live.refresh(&session),
                    Err(worth_query_host::facade::WorthQueryTypedLiveRefreshDenial::PreviewClosed)
                ));
                let (preview, _) = failure.into_parts();
                preview.discard(&home).unwrap()
            }
        };
        assert!(live.current().is_none());
        assert!(matches!(
            live.refresh(&session),
            Err(worth_query_host::facade::WorthQueryTypedLiveRefreshDenial::PreviewClosed)
        ));
        live.close().unwrap();
        assert_eq!(
            receipt.retired_component_count(),
            usize::from(relational) + usize::from(signal)
        );
        assert!(liveness.admit_active_session().is_none());
        assert_eq!(home.active_branch(), main);
        assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &original);
        assert_eq!(session.query(read.clone()).unwrap(), baseline);
        if let Some(candidate) = candidate {
            assert!(session
                .clone()
                .on_branch(candidate)
                .query(read.clone())
                .is_err());
        }
    }
}

#[test]
fn directory_preview_rejects_signal_forks_before_creating_components() {
    use worth_query_host::facade::WorthQueryPreviewForkDenial;

    let clock = WorthQueryAdmissionClock::system();
    let path = super::courts::temp_home_path("preview-authored-retirement");
    let home = super::courts::open_daymark(&path, &clock);
    let session = home.session(owner(&home, &clock));
    let original = session.pin_snapshot().unwrap().selected_commit().clone();
    for mode in [PreviewMode::SignalOnly, PreviewMode::Both] {
        assert!(matches!(
            session.fork_preview("durable", mode),
            Err(WorthQueryPreviewForkDenial::DurableSignalRetirementRequired { recovery: None })
        ));
        assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &original);
    }
    for mode in [PreviewMode::RelationalOnly, PreviewMode::ReadOverlay] {
        let preview = home.fork_preview("durable", mode).unwrap();
        preview.discard(&home).unwrap();
    }
    drop(session);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}
