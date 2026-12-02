//! Whether an impersonated principal may act in a fork, for every standing of
//! its grant at the fork's origin, in live production, in the fork itself and
//! of the forker's grant, and through a nested fork's two origins. Written for
//! the Lean conformance executable (`proofs/lean/semantic_git`,
//! `ForkGrantCeiling`) to `<WORTH_SEMANTIC_GIT_TRACE_DIR>/fork_ceiling.ndjson`.
use std::sync::Mutex;

use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};

use super::forked_home::{on_each_medium, ForkedHome, SandboxFork};
use super::program::identity;
use super::*;

const ALICE: u64 = 2;

fn impersonating(name: &str) -> ForkSpec<worth_query_host::facade::forks::Sandboxed> {
    ForkSpec::sandbox(name).principals(ForkPrincipalPolicy::ImpersonateInSandbox)
}

/// Whether Alice, impersonated by the fork's creator, approves `D1` in it.
fn alice_approves(world: &ForkedHome, fork: &SandboxFork) -> bool {
    let alice = fork
        .impersonate(&world.principal("admin"), identity("alice"), &world.scope())
        .expect("the creator impersonates inside its own fork");
    let session = fork
        .session(&alice, &world.scope())
        .expect("an open fork admits a session");
    approves(&session, "D1")
}

/// Alice's grant inside `fork`: kept as it was copied, revoked, or given.
fn set_local(world: &ForkedHome, fork: &SandboxFork, copied: bool, local: bool) {
    let inside = fork
        .session(&world.principal("admin"), &world.scope())
        .expect("the creator acts in its fork");
    match (copied, local) {
        (true, false) => revoke(&inside, "alice-approves-d1"),
        (false, true) => assign(&inside, "alice-approves-d1-local", ALICE, "approver", "D1"),
        _ => {}
    }
}

fn line(trace: &Mutex<String>, fields: String, approves: bool) {
    trace
        .lock()
        .unwrap()
        .push_str(&format!("{{{fields},\"approves\":{approves}}}\n"));
}

#[test]
fn a_forks_authority_is_the_conjunction_of_its_ceiling() {
    let trace = Mutex::new(String::new());
    for bits in 0..16u8 {
        let [origin, production, forker, local] = [1, 2, 4, 8].map(|bit| bits & bit != 0);
        on_each_medium(&format!("fork-ceiling-trace-{bits}"), |world| {
            let admin = world.session("admin");
            assign(&admin, "admin-approves-d1", 1, "approver", "D1");
            if !origin {
                revoke(&admin, "alice-approves-d1");
            }
            let fork = world.fork("admin", impersonating("ceiling")).unwrap();
            set_local(&world, &fork, origin, local);
            match (origin, production) {
                (false, true) => assign(&admin, "alice-approves-d1-live", ALICE, "approver", "D1"),
                (true, false) => revoke(&admin, "alice-approves-d1"),
                _ => {}
            }
            if !forker {
                revoke(&admin, "admin-approves-d1");
            }
            let fields = format!(
                "\"origins\":[{origin}],\"production\":{production},\"forker\":{forker},\"local\":{local}"
            );
            line(&trace, fields, alice_approves(&world, &fork));
        });
    }
    // A child forked inside its parent, each origin with or without the grant.
    for bits in 0..4u8 {
        let [parent_origin, child_origin] = [1, 2].map(|bit| bits & bit != 0);
        on_each_medium(&format!("fork-ceiling-nested-{bits}"), |world| {
            let admin = world.session("admin");
            assign(&admin, "admin-approves-d1", 1, "approver", "D1");
            if !parent_origin {
                revoke(&admin, "alice-approves-d1");
            }
            let parent = world.fork("admin", impersonating("parent")).unwrap();
            set_local(&world, &parent, parent_origin, child_origin);
            if !parent_origin {
                assign(&admin, "alice-approves-d1-live", ALICE, "approver", "D1");
            }
            let inside = parent
                .session(&world.principal("admin"), &world.scope())
                .unwrap();
            let child = inside
                .branches()
                .fork_environment(impersonating("child"))
                .unwrap();
            drop(inside);
            set_local(&world, &child, child_origin, true);
            let fields = format!(
                "\"origins\":[{child_origin},{parent_origin}],\"production\":true,\"forker\":true,\"local\":true"
            );
            line(&trace, fields, alice_approves(&world, &child));
        });
    }
    let trace = trace.into_inner().unwrap();
    assert!(trace.contains("\"approves\":true") && trace.contains("\"approves\":false"));
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("fork_ceiling.ndjson"),
            trace,
        )
        .unwrap();
    }
}
