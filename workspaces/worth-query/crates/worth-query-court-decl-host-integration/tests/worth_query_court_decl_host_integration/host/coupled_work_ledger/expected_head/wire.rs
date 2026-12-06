use super::{
    assert_head_moved, assert_state, close, head, local_principal, open, publish, Outcome,
    Producer, Program, Session, WorthQueryAdmissionClock, WorthQueryHomeOpenDisposition, SHARED,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};
use worth_query_host::facade::{branches::BranchName, ExpectedHeadDecodeError, ExpectedHeadToken};

const PHASE: &str = "WORTH_EXPECTED_HEAD_PHASE";
const DIRECTORY: &str = "WORTH_EXPECTED_HEAD_DIRECTORY";
const INITIAL: &str = "WORTH_EXPECTED_HEAD_INITIAL";
const CURRENT: &str = "WORTH_EXPECTED_HEAD_CURRENT";
const EMITTED: &str = "EXPECTED_HEAD_WIRE=";

#[test]
fn directory_tokens_guard_keyed_writes_across_processes() {
    let clock = WorthQueryAdmissionClock::system();
    if let Some(phase) = std::env::var_os(PHASE) {
        let path = PathBuf::from(std::env::var_os(DIRECTORY).unwrap());
        let home = open(Some(&path), &clock);
        assert_eq!(
            home.open_disposition(),
            WorthQueryHomeOpenDisposition::Opened
        );
        let session = home.local_session(local_principal(), &clock).unwrap();
        let initial = parse(&std::env::var(INITIAL).unwrap());
        match phase.to_str().unwrap() {
            "first_batch" => commit_first_batch(&session, initial),
            "retry_batch" => refuse_then_retry_batch(&session, initial),
            phase => panic!("unexpected child phase {phase}"),
        }
        drop(session);
        close(home);
        return;
    }

    let directory = worth_harness::tooling::fixture_path::unique_path("wire-head-processes");
    let home = open(Some(&directory), &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let token = head(&session).expected_head();
    assert_eq!(session.undo().cursor().unwrap().head.expected_head(), token);
    let initial = token.to_opaque_string().unwrap();
    drop(session);
    close(home);

    let first = run_child(&directory, "first_batch", &initial, "");
    let second = run_child(&directory, "retry_batch", &initial, &first);
    assert_ne!(first, second);
    std::fs::remove_dir_all(directory).unwrap();
}

fn run_child(path: &Path, phase: &str, initial: &str, current: &str) -> String {
    let module = module_path!().split_once("::").unwrap().1;
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::directory_tokens_guard_keyed_writes_across_processes"),
            "--nocapture",
        ])
        .env(PHASE, phase)
        .env(DIRECTORY, path)
        .env(INITIAL, initial)
        .env(CURRENT, current)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{phase} failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(EMITTED))
        .unwrap_or_else(|| panic!("{phase} did not emit a token: {stdout}"))
        .to_owned()
}

fn commit_first_batch(session: &Session<'_, Program>, initial: ExpectedHeadToken) {
    let before = head(session);
    let result = publish(
        session.batch().at_head(initial),
        1,
        (SHARED, Some(11)),
        Some(101),
    );
    let Outcome::Committed(committed) = result else {
        panic!("an unchanged Directory head must accept the transported token: {result:?}");
    };
    let after = head(session);
    assert_eq!(after.generation(), before.generation() + 1);
    assert_state(session, after, [11, 101]);
    let token = committed.receipt().head_token();
    assert_eq!(token, after.expected_head());
    emit(token);
}

fn refuse_then_retry_batch(session: &Session<'_, Program>, initial: ExpectedHeadToken) {
    let before = head(session);
    let current = parse(&std::env::var(CURRENT).unwrap());
    let (stale, ledger) = session.with_work_ledger().record(|session| {
        publish(
            session.batch().at_head(initial),
            2,
            (SHARED, Some(12)),
            Some(102),
        )
    });
    assert_head_moved(stale);
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    assert_state(session, before, [11, 101]);

    let (replay, ledger) = session.with_work_ledger().record(|session| {
        publish(
            session.batch().at_head(initial),
            1,
            (SHARED, Some(11)),
            Some(101),
        )
    });
    let Outcome::RecoveredCommitted(recovered) = replay else {
        panic!("the original committed key takes precedence over its stale token: {replay:?}");
    };
    assert_eq!(recovered.head_token(), Some(current));
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    assert_state(session, before, [11, 101]);

    let result = publish(
        session.batch().at_head(current),
        2,
        (SHARED, Some(12)),
        Some(102),
    );
    let Outcome::Committed(committed) = result else {
        panic!("the refused key is available for a retry at the current head: {result:?}");
    };
    let after = head(session);
    assert_eq!(after.generation(), before.generation() + 1);
    assert_state(session, after, [12, 102]);
    emit(committed.receipt().head_token());
}

#[test]
fn tokens_refuse_independent_directories_at_equal_heads() {
    let clock = WorthQueryAdmissionClock::system();
    let left_path = worth_harness::tooling::fixture_path::unique_path("wire-head-origin");
    let right_path = worth_harness::tooling::fixture_path::unique_path("wire-head-target");
    let left = open(Some(&left_path), &clock);
    let right = open(Some(&right_path), &clock);
    {
        let source = left.local_session(local_principal(), &clock).unwrap();
        let target = right.local_session(local_principal(), &clock).unwrap();
        for session in [&source, &target] {
            assert!(matches!(
                publish(session.batch(), 1, (SHARED, Some(11)), Some(101)),
                Outcome::Committed(_)
            ));
        }
        let origin = head(&source);
        let before = head(&target);
        assert_eq!(origin.selected_commit().ordinal(), 1);
        assert_eq!(before.selected_commit().ordinal(), 1);
        assert_eq!(origin.generation(), before.generation());
        assert_head_moved(publish(
            target.batch().at_head(round_trip(origin.expected_head())),
            2,
            (SHARED, Some(12)),
            Some(102),
        ));
        assert_state(&target, before, [11, 101]);
    }
    close(left);
    close(right);
    std::fs::remove_dir_all(left_path).unwrap();
    std::fs::remove_dir_all(right_path).unwrap();
}

#[test]
fn tokens_refuse_sibling_branches_forked_from_the_same_head() {
    let clock = WorthQueryAdmissionClock::system();
    let directory = worth_harness::tooling::fixture_path::unique_path("wire-head-branches");
    let home = open(Some(&directory), &clock);
    {
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let branches = parent.branches();
        let source = branches.observe(parent.branch()).unwrap();
        let fork = |name| {
            let child = branches
                .create_branch(
                    parent.branch(),
                    &BranchName::new(name).unwrap(),
                    source.revision(),
                )
                .unwrap();
            Session::clone(&parent).on_branch(child.branch())
        };
        let left = head(&fork("left"));
        let right = fork("right");
        let before = head(&right);
        assert_eq!(left.generation(), before.generation());
        assert_head_moved(publish(
            right.batch().at_head(round_trip(left.expected_head())),
            1,
            (SHARED, Some(11)),
            Some(101),
        ));
        assert_eq!(head(&right), before);
        assert_eq!(super::outputs(&right), [0, 0]);
    }
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_wire_codec_rejects_malformed_and_modified_tokens() {
    let clock = WorthQueryAdmissionClock::system();
    let directory = worth_harness::tooling::fixture_path::unique_path("wire-head-codec");
    let home = open(Some(&directory), &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let token = head(&session).expected_head();
    let wire = token.to_opaque_string().unwrap();
    assert_eq!(round_trip(token), token);

    let (prefix, body) = wire.split_once('.').unwrap();
    let bad_version = format!("{}2.{body}", prefix.trim_end_matches('1'));
    let bad_character = format!("{prefix}.!{}", &body[1..]);
    let multibyte = format!("{prefix}.é{}", &body[2..]);
    for malformed in ["", &wire[1..], &bad_version, &bad_character, &multibyte] {
        assert_eq!(
            ExpectedHeadToken::parse_opaque_string(malformed),
            Err(ExpectedHeadDecodeError::InvalidFormat)
        );
    }
    let replacement = if body.starts_with('a') { 'b' } else { 'a' };
    let modified = format!("{prefix}.{replacement}{}", &body[1..]);
    assert_eq!(
        ExpectedHeadToken::parse_opaque_string(&modified),
        Err(ExpectedHeadDecodeError::ChecksumMismatch)
    );

    drop(session);
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn memory_tokens_are_local_to_their_home() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let token = head(&home.local_session(local_principal(), &clock).unwrap()).expected_head();
    assert_eq!(token.to_opaque_string(), None);

    let other = open(None, &clock);
    let session = other.local_session(local_principal(), &clock).unwrap();
    let before = head(&session);
    assert_head_moved(publish(
        session.batch().at_head(token),
        1,
        (SHARED, Some(11)),
        Some(101),
    ));
    assert_eq!(head(&session), before);
}

fn parse(wire: &str) -> ExpectedHeadToken {
    ExpectedHeadToken::parse_opaque_string(wire).unwrap()
}

fn round_trip(token: ExpectedHeadToken) -> ExpectedHeadToken {
    parse(&token.to_opaque_string().unwrap())
}

fn emit(token: ExpectedHeadToken) {
    println!("{EMITTED}{}", token.to_opaque_string().unwrap());
}
