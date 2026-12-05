//! Recovery after repacks: the vacated generations were covered by a
//! checkpoint before they left membership, so WAL replay never redoes onto
//! a page no root routes. Every current value reads exactly as published,
//! and no value an earlier generation held is routed again.
use super::{
    current_values, expected_values, open_home, repack, repack_until_idle, routed_records,
    seal_sparse_history,
};
use crate::media_case::with_world_serving;

const ROUNDS: u64 = 6;

#[test]
fn every_current_value_survives_a_crash_after_repacks_vacate_its_generations() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-crash");
    let home = open_home(&location, true);
    let routed = with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        assert!(repack_until_idle(serving) >= 2);
        // Commits after the repacks stay WAL-only until recovery replays them.
        seal_sparse_history(serving, ROUNDS, 2);
        assert_eq!(current_values(serving), expected_values(ROUNDS + 2));
        routed_records(serving)
    });
    // Crash: no checkpoint and no close after the last commits.
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        assert_eq!(current_values(serving), expected_values(ROUNDS + 2));
        assert_eq!(routed_records(serving), routed);
        // The recovered runtime keeps repacking and committing.
        let pass = repack(serving, 64);
        assert!(pass.repacked_generations >= 1, "{pass:?}");
        seal_sparse_history(serving, ROUNDS + 2, 1);
        assert_eq!(current_values(serving), expected_values(ROUNDS + 3));
    });
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        assert_eq!(current_values(serving), expected_values(ROUNDS + 3));
    });
    drop(home);
}

#[test]
fn recovery_routes_no_value_a_vacated_generation_held() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-crash-released");
    let home = open_home(&location, true);
    let routed = with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        let routed = routed_records(serving);
        assert!(repack_until_idle(serving) >= 2);
        routed
    });
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        // Released churned values are neither routed again nor current.
        assert_eq!(routed_records(serving), routed);
        assert_eq!(current_values(serving), expected_values(ROUNDS));
    });
    drop(home);
}
