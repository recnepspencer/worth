//! One edit envelope stamps one instant across a body birth, a handler and
//! the commit invariant, even under a source that ticks on every read; a
//! Directory Home reopens a birth with its original stamp.
use crate::time::TickingClock;
use crate::time::{controlled_at, unix_nanos};
use std::path::PathBuf;
use std::sync::Arc;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::{
    WorthQueryDerivedEditStageKey, WorthQueryEditEnvelopeOutcome, WorthQueryEditStageControls,
    WorthQueryExplicitEditStageKey,
};

use super::program::{open, open_directory, owner};
use super::schema::{NoteDesk, OpenTicket, TicketKey};
use super::{at, desk, entry, ticket};

#[test]
fn a_body_birth_a_handler_and_the_commit_invariant_observe_one_ticking_instant() {
    let funding = worth_query_host::facade::historical_cursor::SerialRequest::from_memory(
        worth_query_host::facade::historical_cursor::SerialMemoryBudget::new(Some(
            256 * 1024 * 1024,
        )),
        worth_query_host::facade::historical_cursor::CancellationSource::new().token(),
        None,
    );
    let start = at(2026, 11, 27, 1, 30);
    let home = open(TickingClock::new(start));
    let session = home.session(owner(&home));
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    );
    let request = session.request(&scope);
    macro_rules! first {
        ($draft:expr, $ticket_key:expr) => {
            $draft
                .ordered()
                .stage_with_key::<ApplicationNoOutputGraph, _, _, _>(
                    OpenTicket { desk: 1, ticket: 5 },
                    (),
                    WorthQueryEditStageControls::default(),
                    WorthQueryExplicitEditStageKey::new(TicketKey($ticket_key)),
                )
        };
    }
    let (mut opened, mut noted) = (None, None);
    let outcome = session
        .batch()
        .ordered()
        .run("body-and-handler", |stages| {
            opened = Some(
                stages.push_stage_with_key::<ApplicationNoOutputGraph, _, _, _>(
                    OpenTicket { desk: 1, ticket: 5 },
                    (),
                    WorthQueryEditStageControls::default(),
                    WorthQueryExplicitEditStageKey::new(TicketKey(91)),
                ),
            );
            noted = Some(
                stages.push_stage_with_key::<ApplicationNoOutputGraph, _, _, _>(
                    NoteDesk { desk: 1 },
                    (),
                    WorthQueryEditStageControls::default(),
                    WorthQueryDerivedEditStageKey,
                ),
            );
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
        .unwrap();
    let opened = opened.unwrap();
    let noted = noted.unwrap();
    let WorthQueryEditEnvelopeOutcome::Committed(receipt) = outcome else {
        panic!("both typed stages must commit: {outcome:?}");
    };
    assert_eq!(receipt.stage_count(), 2);
    let _: &() = receipt.result(&opened).unwrap();
    let noted_at = receipt.result(&noted).unwrap();
    assert!(*noted_at >= at(2026, 11, 27, 1, 30));
    assert_ne!(
        receipt.stage_identity(&opened).unwrap(),
        receipt.stage_identity(&noted).unwrap()
    );
    let retry = |ticket_key| {
        first!(request.edit_envelope(), ticket_key)
            .stage_with_key::<ApplicationNoOutputGraph, _, _, _>(
                NoteDesk { desk: 1 },
                (),
                WorthQueryEditStageControls::default(),
                WorthQueryDerivedEditStageKey,
            )
            .idempotency("body-and-handler")
            .resolve_idempotency(
                home.runtime(),
                worth_query_host::facade::historical_cursor::ExecutionRequest::serial(&funding),
            )
            .unwrap()
    };
    assert!(matches!(
        retry(91),
        WorthQueryEditEnvelopeOutcome::RecoveredCommitted(_)
            | WorthQueryEditEnvelopeOutcome::AlreadyCommitted(_)
    ));
    assert!(matches!(
        retry(92),
        WorthQueryEditEnvelopeOutcome::IdempotencyIntentDrift
    ));
    let born = ticket(&home, 5).created_at;
    assert_eq!(
        born,
        desk(&home).noted_at,
        "body and handler share one instant"
    );
    assert_eq!(
        born,
        entry(&home, 5).opened_at,
        "root and child share it too"
    );
    assert!(born.micros_since_unix_epoch >= start.micros_since_unix_epoch);
}

fn temp_home_path(label: &str) -> PathBuf {
    let mut path =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("body-admission-time-{label}"));
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    path
}

#[test]
fn a_directory_home_reopens_a_birth_with_its_original_stamp_after_the_clock_moves() {
    for clean in [true, false] {
        let path = temp_home_path(if clean { "clean" } else { "dropped" });
        let clock = controlled_at(at(2026, 11, 27, 1, 30));
        let home = open_directory(&path, clock.clone());
        home.session(owner(&home))
            .run(OpenTicket { desk: 1, ticket: 3 })
            .expect("the birth commits");
        if clean {
            home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .expect("Home closes")
                .reclaim();
        } else {
            drop(home);
        }
        clock.set_wall_unix_nanos(unix_nanos(at(2026, 12, 15, 12, 0)));
        let home = open_directory(&path, clock.clone());
        assert_eq!(ticket(&home, 3).created_at, at(2026, 11, 27, 1, 30));
        assert_eq!(entry(&home, 3).opened_at, at(2026, 11, 27, 1, 30));
        home.session(owner(&home))
            .run(OpenTicket { desk: 1, ticket: 4 })
            .expect("a birth after reopen commits");
        assert_eq!(ticket(&home, 4).created_at, at(2026, 12, 15, 12, 0));
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("Home closes")
            .reclaim();
    }
}
