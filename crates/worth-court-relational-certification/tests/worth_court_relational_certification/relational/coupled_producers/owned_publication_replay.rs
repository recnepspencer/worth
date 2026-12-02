//! A source-scope-owned output publication replays from the WAL (#393).
//!
//! The live commit seeds its output source scope into current ownership and
//! allocates the ownership rows that publication writes. Tail replay has no
//! application authority, so it re-admits the recorded publication from the
//! durable envelope and must reproduce exactly those allocations.
use super::*;

/// Publish one Birth of `family` and replay the world's whole history cold.
fn birth_then_replay(world: &World, execution: &ExecutionRequest<'_, '_>, family: &str) {
    world.birth(execution, family, "output");
    let (cold, installed) = world
        .replay_installed(execution)
        .unwrap_or_else(|stop| panic!("WAL replay of a {family} Birth: {stop:?}"));
    let basis = cold.observe_branch(&cold.main_branch_identity()).unwrap().1;
    assert!(
        cold.readmit_required_output_route_absence(
            execution,
            &installed,
            &basis,
            &world.meaning(family)
        )
        .unwrap()
        .is_none(),
        "the replayed root positions the published {family} route"
    );
}

#[test]
fn a_source_scope_owned_birth_replays_with_history_parity() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    birth_then_replay(&World::new(execution, true, true), execution, "owned");
}

#[test]
fn an_unowned_birth_replays_with_history_parity() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    birth_then_replay(&World::new(execution, true, true), execution, "unowned");
}
