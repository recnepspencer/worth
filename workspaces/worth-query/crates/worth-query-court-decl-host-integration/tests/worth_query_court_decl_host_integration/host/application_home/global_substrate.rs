//! Global records are live everywhere, while their writes and grants are isolated.
mod blobs;
mod cross_branch;
mod recovery;
mod schema;
mod trace;
mod world;

use std::{path::PathBuf, sync::Barrier};
use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};
use worth_query_host::{
    ExpectedSubstrateRev, GlobalQueryDenial, SessionGlobalDenial, SubstrateDenial,
};
use worth_relational::facade::transactions::InvariantViolationFields;
use worth_runtime_world::facade::GlobalRelationalDenial;

use self::trace::{Branch, Refusal, Trace};
use self::world::*;

fn directory() -> PathBuf {
    worth_harness::tooling::fixture_path::unique_path("query-global-substrate")
}

#[test]
fn disjoint_writes_are_visible_in_main_and_an_existing_branch() {
    for path in [None, Some(directory())] {
        let world = World::open(path.as_deref(), true);
        world.assert_branches(&[PRIMARY]);
        let branch = world.cut_branch().branch();
        let main = world.session(OWNER);
        let existing = world.session(OWNER).on_branch(branch);
        let branch_heads = || {
            [main.branch(), branch]
                .map(|branch| main.branches().observe(branch).unwrap().revision())
        };
        let branched_before = branch_heads();
        let initial = existing.global().snapshot().unwrap();
        assert_eq!(settings(&initial), INITIAL);
        let mut trace = Trace::memory(path.is_none(), "global-disjoint-writes", initial.rev());

        let ready = Barrier::new(2);
        let left = set(&main, KEYS[0], WRITTEN[0]);
        let right = set(&existing, KEYS[1], WRITTEN[1]);
        let mut committed = std::thread::scope(|threads| {
            let main_write = threads.spawn(|| {
                ready.wait();
                (main.global().run(left).unwrap().sequence(), 0)
            });
            let branch_write = threads.spawn(|| {
                ready.wait();
                (existing.global().run(right).unwrap().sequence(), 1)
            });
            [main_write.join().unwrap(), branch_write.join().unwrap()]
        });
        committed.sort();
        let [first, last] = committed.map(|(sequence, _)| sequence);
        assert_eq!(first.position(), initial.rev().sequence().position() + 1);
        assert_eq!(last.position(), first.position() + 1);
        for (sequence, key) in committed {
            trace.committed([Branch::Main, Branch::Existing][key], key, None, sequence);
        }
        for (session, branch) in [(&main, Branch::Main), (&existing, Branch::Existing)] {
            let current = session.global().snapshot().unwrap();
            assert_eq!(settings(&current), WRITTEN);
            assert_eq!(current.rev().sequence(), last);
            trace.snapshot(branch, &current);
        }
        assert_eq!(
            settings(&initial),
            INITIAL,
            "the held global snapshot stays pinned"
        );
        assert_eq!(branch_heads(), branched_before);
        world.assert_branches(&[BRANCH, PRIMARY]);
        trace.finish();
    }
}

#[test]
fn native_uniqueness_refuses_duplicate_global_values_without_advancing() {
    for path in [None, Some(directory())] {
        let world = World::open(path.as_deref(), true);
        let session = world.session(OWNER);
        let before = session.global().snapshot().unwrap();
        assert_eq!(settings(&before), INITIAL);
        let duplicate = session.global().run(set(&session, KEYS[1], INITIAL[0]));
        assert!(
            matches!(duplicate,
                Err(SessionGlobalDenial::Operation(GlobalQueryDenial::Relational(
                    GlobalRelationalDenial::Commit(ref error),
                ))) if matches!(error.invariant_violation_fields(), Some(InvariantViolationFields::UniqueEntityField { .. }))
            ),
            "{duplicate:?}"
        );
        let after = session.global().snapshot().unwrap();
        assert_eq!(after.rev(), before.rev());
        assert_eq!(settings(&after), INITIAL);
    }
}

#[test]
fn global_receipts_distinguish_principal_revision_from_pinned_data_revision() {
    for path in [None, Some(directory())] {
        let world = World::open(path.as_deref(), true);
        let branch = world.cut_branch().branch();
        let actor = world.session(OWNER).on_branch(branch);
        let pinned = actor.global().snapshot().unwrap();
        let before = pinned.rev().sequence();
        let receipt = actor
            .global()
            .run(set(&actor, KEYS[0], WRITTEN[0]))
            .unwrap();
        assert_eq!(receipt.principal_sequence(), before);

        let old = setting(&pinned, KEYS[0]);
        assert_eq!(old.value, Some(INITIAL[0]));
        assert_eq!(old.sequence, before);
        assert_eq!(old.principal_sequence, receipt.sequence());

        let fresh = actor.global().snapshot().unwrap();
        let current = setting(&fresh, KEYS[0]);
        assert_eq!(current.value, Some(WRITTEN[0]));
        assert_eq!(current.sequence, receipt.sequence());
        assert_eq!(current.principal_sequence, receipt.sequence());
    }
}

#[test]
fn a_grant_committed_in_an_existing_branch_cannot_authorize_global_writes() {
    for path in [None, Some(directory())] {
        let world = World::open(path.as_deref(), true);
        let branch = world.cut_branch().branch();
        let owner = world.session(OWNER);
        let main = world.session(BRANCH_ONLY);
        let existing = world.session(BRANCH_ONLY).on_branch(branch);
        let initial = owner.global().snapshot().unwrap();
        let mut trace = Trace::memory(path.is_none(), "global-branch-grants", initial.rev());

        assert!(!branch_has_grant(&existing));
        grant_on_branch(&existing);
        assert!(branch_has_grant(&existing));
        assert!(!branch_has_grant(&main));
        let after_grant = owner.global().snapshot().unwrap();
        assert_eq!(after_grant.rev(), initial.rev());
        assert_eq!(settings(&after_grant), INITIAL);
        trace.branch_grant(&after_grant);

        let result = existing.global().run(set(&existing, KEYS[0], WRITTEN[0]));
        assert!(
            matches!(result, Err(SessionGlobalDenial::AuthorizationDenied)),
            "{result:?}"
        );
        let after = owner.global().snapshot().unwrap();
        assert_eq!(after.rev(), initial.rev());
        assert_eq!(settings(&after), INITIAL);
        trace.refused(Refusal::Unauthorized(None), 0, &after);

        let sequence = owner
            .global()
            .run(set(&owner, KEYS[1], WRITTEN[1]))
            .unwrap()
            .sequence();
        trace.committed(Branch::Main, 1, None, sequence);
        let stale = existing
            .global()
            .run_cas(initial.rev(), set(&existing, KEYS[0], WRITTEN[0]));
        assert!(
            matches!(stale, Err(SessionGlobalDenial::AuthorizationDenied)),
            "an unauthorized CAS must not disclose the new global revision: {stale:?}"
        );
        let after = owner.global().snapshot().unwrap();
        assert_eq!(after.rev().sequence(), sequence);
        assert_eq!(settings(&after), [INITIAL[0], WRITTEN[1]]);
        trace.refused(Refusal::Unauthorized(Some(initial.rev())), 0, &after);
        trace.finish();
    }
}

#[test]
fn an_impersonating_sandbox_reads_new_global_truth_and_cannot_write_it() {
    for path in [None, Some(directory())] {
        let world = World::open(path.as_deref(), true);
        let owner = world.session(OWNER);
        let initial = owner.global().snapshot().unwrap();
        let mut trace = Trace::memory(path.is_none(), "global-sandbox", initial.rev());
        let fork = owner
            .branches()
            .fork_environment(
                ForkSpec::sandbox("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
            )
            .expect("the real Home creates an impersonating sandbox");
        let principal = fork
            .impersonate(&world.principal(OWNER), identity(READER), &world.scope())
            .expect("the creator can impersonate a different admitted subject");
        assert_eq!(principal.identity(), &identity(READER));
        let sandbox = fork.session(&principal, &world.scope()).unwrap();
        let before = sandbox.global().snapshot().unwrap();
        assert_eq!(settings(&before), INITIAL);
        assert_eq!(before.rev(), initial.rev());
        trace.snapshot(Branch::Sandbox, &before);

        let sequence = owner
            .global()
            .run_cas(initial.rev(), set(&owner, KEYS[0], WRITTEN[0]))
            .unwrap()
            .sequence();
        trace.committed(Branch::Main, 0, Some(initial.rev()), sequence);
        let visible = sandbox.global().snapshot().unwrap();
        assert_eq!(visible.rev().sequence(), sequence);
        assert_eq!(settings(&visible), [WRITTEN[0], INITIAL[1]]);
        trace.snapshot(Branch::Sandbox, &visible);

        assert_stale_for_unchanged_key(&owner, initial.rev(), visible.rev(), &mut trace);

        let creator_in_fork = fork
            .session(&world.principal(OWNER), &world.scope())
            .unwrap();
        let reselected = Session::clone(&creator_in_fork).on_branch(owner.branch());
        for (selection, session) in [
            ("sandbox", &*sandbox),
            ("main selected from sandbox", &reselected),
        ] {
            let denied = session.global().run(set(session, KEYS[1], WRITTEN[1]));
            assert!(
                matches!(
                    denied,
                    Err(SessionGlobalDenial::Substrate(
                        SubstrateDenial::SandboxGlobalWrite
                    ))
                ),
                "{selection}: {denied:?}"
            );
        }
        let after = owner.global().snapshot().unwrap();
        assert_eq!(after.rev(), visible.rev());
        assert_eq!(settings(&after), [WRITTEN[0], INITIAL[1]]);
        trace.refused(Refusal::Sandbox, 1, &after);
        trace.finish();
    }
}

fn assert_stale_for_unchanged_key(
    owner: &Session<'_>,
    observed: ExpectedSubstrateRev,
    live: ExpectedSubstrateRev,
    trace: &mut Trace,
) {
    let stale = owner
        .global()
        .run_cas(observed, set(owner, KEYS[1], WRITTEN[1]));
    assert!(
        matches!(stale, Err(SessionGlobalDenial::Substrate(
            SubstrateDenial::SubstrateHeadMoved { expected, current }
        )) if expected == observed && current == live),
        "a write to the other key invalidates the substrate-wide CAS: {stale:?}"
    );
    let after = owner.global().snapshot().unwrap();
    assert_eq!(after.rev(), live);
    assert_eq!(settings(&after), [WRITTEN[0], INITIAL[1]]);
    trace.refused(Refusal::Stale(observed), 1, &after);
}
