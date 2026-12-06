//! Caller-keyed head comparisons through the same public Host on both media.
mod schema;

use std::{path::Path, process::Command, sync::Barrier, time::Duration};
use worth_foundational::facade::RecordedCommitIdentity;

use worth_query_decl::facade::{
    application_program::ApplicationRuleLeaf, authentication::*,
    worth_query_authentication_audience, worth_query_authentication_method,
    worth_query_principal_issuer,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
        },
        application_installation::ApplicationBuildIdentity,
        branches::BranchAuthorization,
        eligibility::WorthQueryEligibilityQuestion,
        primary_graph::{
            WorthQueryApplicationCommitReceipt, WorthQueryApplicationEntityKey,
            WorthQueryApplicationEntitySeed, WorthQueryApplicationIdempotencyResolution,
            WorthQueryApplicationPrincipalKey,
        },
        undo::UndoHeadToken,
        worth_query_home_program, ExpectedHeadToken, WorthQueryHomeCloseOptions,
        WorthQueryHomeOpenDisposition, WorthQuerySessionRunDenial,
    },
    Home, HomeConfig, Session,
};

use crate::directory::TestDirectory;
use schema::*;

worth_query_authentication_method!(Method);
worth_query_authentication_audience!(Audience);
worth_query_principal_issuer!(Issuer);

worth_query_home_program! {
    pub program Program for Schema {
        owner: "keyed-head",
        identity: "keyed-head.program.v1",
        members: [Records, PrincipalBinding, Access],
        rules: ApplicationRuleLeaf,
        feature: Cells {
            schema: |schema| { schema };
            body_action(SetBinding, Set) {
                operation: SetOp::reference().typed_body()
                    .assign_input(CellRow::COL.value, SetValue::value_input())
                    .finish_pure_definition();
            };
        },
        installable: {
            fn branch_authorization() -> Option<BranchAuthorization<Self::Schema>> {
                let read = WorthQueryEligibilityQuestion::new(Context, ability(), PrincipalRow::COL.id, 1);
                Some(BranchAuthorization::reading(read))
            }
        },
    }
}

#[test]
fn keyed_head_comparison_and_retry_on_memory() {
    exercise_live(&open(None));
}

#[test]
fn keyed_head_comparison_and_retry_on_live_directory() {
    let directory = TestDirectory::new("keyed-head-live");
    exercise_live(&open(Some(directory.path())));
}

#[test]
fn cold_directory_reopens_replay_the_original_at_later_heads() {
    let directory = TestDirectory::new("keyed-head-reopen");
    let path = directory.path();
    let home = open(Some(path));
    let (initial_wire, revision, commit, outcome, key_identity) = {
        let session = session(&home);
        let r0 = head(&session);
        let original = session.run_with_key_at_head(set(1, 10), &1, r0).unwrap();
        let receipt = original.receipt();
        (
            r0.expected_head().to_opaque_string().unwrap(),
            RecordedCommitIdentity::from(*original.revision()),
            receipt.commit_reference().clone(),
            receipt.outcome_identity().unwrap(),
            *receipt.idempotency_binding().key_identity(),
        )
    };
    let recover_original = |session: &Session<'_, Program>| {
        let expected = ExpectedHeadToken::parse_opaque_string(&initial_wire).unwrap();
        let attempted = session.run_with_key_at_head(set(1, 10), &1, expected);
        let Err(WorthQuerySessionRunDenial::RecoveredCommitted(receipt)) = attempted else {
            panic!("expected the original Directory receipt, got {attempted:?}");
        };
        assert_eq!(receipt.commit_reference(), &commit);
        assert_eq!(receipt.outcome_identity(), outcome);
        assert_eq!(receipt.idempotency_key_identity(), &key_identity);
        assert_eq!(receipt.new_product_head().selected_commit(), revision);
        receipt
    };
    close(home);

    let home = open(Some(path));
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let (recovered_at_r1, next_revision) = {
        let session = session(&home);
        let r1 = head(&session);
        let recovered = recover_original(&session);
        assert_eq!(head(&session), r1);
        let stale = ExpectedHeadToken::parse_opaque_string(&initial_wire).unwrap();
        assert!(matches!(
            session.run_with_key_at_head(set(2, 20), &2, stale),
            Err(WorthQuerySessionRunDenial::HeadMoved)
        ));
        assert_eq!(head(&session), r1);
        let next = session
            .run_with_key_at_head(set(2, 20), &2, recovered.head_token().unwrap())
            .unwrap();
        assert_eq!(head(&session).selected_commit(), next.revision());
        (recovered, RecordedCommitIdentity::from(*next.revision()))
    };
    close(home);

    let home = open(Some(path));
    let session = session(&home);
    let r2 = head(&session);
    assert_eq!(
        RecordedCommitIdentity::from(*r2.selected_commit()),
        next_revision
    );
    assert_eq!(recover_original(&session), recovered_at_r1);
    assert_eq!(head(&session), r2);
}

#[test]
fn one_shot_key_modes_publish_across_directory_reopens() {
    const DIRECTORY: &str = "WORTH_ONE_SHOT_HEAD_DIRECTORY";
    const EXPECTED: &str = "WORTH_ONE_SHOT_HEAD_WIRE";
    if let Some(path) = std::env::var_os(DIRECTORY) {
        let expected =
            ExpectedHeadToken::parse_opaque_string(&std::env::var(EXPECTED).unwrap()).unwrap();
        let home = open(Some(Path::new(&path)));
        assert_eq!(
            home.open_disposition(),
            WorthQueryHomeOpenDisposition::Opened
        );
        let session = session(&home);
        let before = head(&session);
        let commit = session
            .run_with_key_at_head(set(1, 30), &42, expected)
            .unwrap();
        let after = head(&session);
        assert_eq!(after.selected_commit(), commit.revision());
        assert_eq!(after.generation(), before.generation() + 1);
        assert_eq!(commit.receipt().head_token(), after.expected_head());
        drop(commit);
        drop(session);
        close(home);
        return;
    }

    let directory = TestDirectory::new("one-shot-key-modes");
    let path = directory.path();

    let home = open(Some(path));
    let first = {
        let session = session(&home);
        let commit = session.run(set(1, 10)).unwrap();
        assert_eq!(head(&session).selected_commit(), commit.revision());
        RecordedCommitIdentity::from(*commit.revision())
    };
    close(home);

    let home = open(Some(path));
    let expected = {
        let session = session(&home);
        let before = head(&session);
        assert_eq!(
            RecordedCommitIdentity::from(*before.selected_commit()),
            first
        );
        let commit = session.run_with_key(set(2, 20), &41).unwrap();
        assert_eq!(head(&session).selected_commit(), commit.revision());
        commit.receipt().head_token().to_opaque_string().unwrap()
    };
    close(home);

    let module = module_path!().split_once("::").unwrap().1;
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::one_shot_key_modes_publish_across_directory_reopens"),
        ])
        .env(DIRECTORY, path)
        .env(EXPECTED, expected)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed; 0 failed"),
        "the keyed writer process failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn competing_fresh_keys_can_publish_only_one_successor() {
    let directory = TestDirectory::new("keyed-head-competition");
    for path in [None, Some(directory.path())] {
        let home = &open(path);
        let r0 = head(&session(home));
        let ready = &Barrier::new(2);
        let (left, right) = std::thread::scope(|threads| {
            let left = threads.spawn(|| {
                let session = session(home);
                ready.wait();
                session.run_with_key_at_head(set(1, 10), &1, r0)
            });
            let right = threads.spawn(|| {
                let session = session(home);
                ready.wait();
                session.run_with_key_at_head(set(2, 20), &2, r0)
            });
            (left.join().unwrap(), right.join().unwrap())
        });
        let winner = match (left, right) {
            (Ok(winner), Err(WorthQuerySessionRunDenial::HeadMoved))
            | (Err(WorthQuerySessionRunDenial::HeadMoved), Ok(winner)) => winner,
            outcomes => panic!("expected one commit and one head refusal, got {outcomes:?}"),
        };
        let r1 = head(&session(home));
        assert_eq!(r1.selected_commit(), winner.revision());
        assert_eq!(r1.generation(), r0.generation() + 1);
    }
}

fn exercise_live(home: &Home<Program>) {
    let session = session(home);
    let r0 = head(&session);
    let original = session.run_with_key_at_head(set(1, 10), &1, r0).unwrap();
    let r1 = head(&session);
    assert_eq!(r1.selected_commit(), original.revision());
    assert_eq!(r1.generation(), r0.generation() + 1);
    replay(&session, r0, original.receipt());
    assert_eq!(head(&session), r1);

    assert!(matches!(
        session.run_with_key_at_head(set(1, 11), &1, r0),
        Err(WorthQuerySessionRunDenial::IdempotencyIntentDrift)
    ));
    assert!(matches!(
        session.run_with_key_at_head(set(2, 20), &2, r0),
        Err(WorthQuerySessionRunDenial::HeadMoved)
    ));
    assert_eq!(head(&session), r1);
    let resolution = session.batch().resolve_idempotency(set(2, 20), &2).unwrap();
    assert!(matches!(
        resolution.resolution(),
        WorthQueryApplicationIdempotencyResolution::Unseen
    ));

    let next = session.run_with_key_at_head(set(2, 20), &2, r1).unwrap();
    let r2 = head(&session);
    assert_eq!(r2.selected_commit(), next.revision());
    assert_eq!(r2.generation(), r1.generation() + 1);
    replay(&session, r0, original.receipt());
    replay(&session, r1, original.receipt());
    assert_eq!(head(&session), r2);
}

fn replay(
    session: &Session<'_, Program>,
    expected: UndoHeadToken,
    original: &WorthQueryApplicationCommitReceipt,
) {
    let publication = original.committed_product_publication();
    match session.run_with_key_at_head(set(1, 10), &1, expected) {
        Err(WorthQuerySessionRunDenial::AlreadyCommitted(receipt)) => {
            assert_eq!(original.commit_reference(), receipt.commit_reference());
            assert_eq!(original.outcome_identity(), receipt.outcome_identity());
            assert_eq!(
                publication.composite_commit(),
                receipt.committed_product_publication().composite_commit()
            );
        }
        Err(WorthQuerySessionRunDenial::RecoveredCommitted(receipt)) => {
            assert_eq!(original.commit_reference(), receipt.commit_reference());
            assert_eq!(
                original.outcome_identity(),
                Some(receipt.outcome_identity())
            );
            assert_eq!(
                original.idempotency_binding().key_identity(),
                receipt.idempotency_key_identity()
            );
            assert_eq!(
                receipt.new_product_head().selected_commit(),
                RecordedCommitIdentity::from(*publication.composite_commit()),
            );
        }
        other => panic!("the same intent must recover its committed receipt, got {other:?}"),
    }
}

fn head(session: &Session<'_, Program>) -> UndoHeadToken {
    session
        .pin_snapshot()
        .unwrap()
        .head_token()
        .unwrap()
        .unwrap()
}

fn set(id: u64, value: u64) -> SetValue {
    SetValue { id, value }
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, "principal").unwrap()
}

fn session(home: &Home<Program>) -> Session<'_, Program> {
    let principal =
        WorthQueryLocalProcessPrincipal::new(identity(), Audience, Method, Duration::from_secs(60))
            .unwrap();
    home.local_session(principal, &WorthQueryAdmissionClock::system())
        .unwrap()
}

fn open(path: Option<&Path>) -> Home<Program> {
    let build = ApplicationBuildIdentity::parse("00000000-1000-4000-8000-00000000001a").unwrap();
    let config = HomeConfig::desktop_default(build).with_initial_state(|_, graph, installed| {
        let binding = installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap();
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new("principal").unwrap(),
            1,
            identity(),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
        for id in [1, 2] {
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Cell::reference(),
                    WorthQueryApplicationEntityKey::new(format!("cell-{id}")).unwrap(),
                )
                .field(CellRow::COL.id, id)
                .field(CellRow::COL.value, 0),
            )?;
        }
        Ok(())
    });
    match path {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap()
}

fn close(home: Home<Program>) {
    use worth_query_host::HomeCloseWithRefused;
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap_or_else(|refusal| match refusal {
            HomeCloseWithRefused::Close(cause) => {
                panic!("close refused: {cause:?}, {:?}", cause.query_denial())
            }
            other => panic!("close refused: {other:?}"),
        })
        .reclaim();
}
