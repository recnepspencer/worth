//! A witnessed pin behind the head cannot publish the answers it computes.
//! Every question still has one answer during the current settlement.
use super::reports::{reporting, Band, Reports};
use super::*;
use crate::suite::one_job::{AskOnce, SaveOnce};

const READABLE: [ScopeKey; 4] = [OWNERS[0], OWNERS[1], OWNERS[2], APART];

#[test]
fn a_changed_child_is_recalled_during_parent_rerun_on_a_pin_behind_head() {
    let (world, reports) = reporting(&RamDisk::new(), &READABLE);
    let q = world.band(2);
    assert_eq!(world.pin().once::<Report>(q).unwrap(), 1);
    assert_eq!(reports.take(), [2, 1, 0]);
    edit_ops(
        &world.author,
        vec![YardOp::SetGap {
            part: world.parts[2],
            gap: 17,
        }],
    );
    let pin = world.pin();
    edit_ops(
        &world.author,
        vec![YardOp::SetGap {
            part: world.parts[2],
            gap: 37,
        }],
    );
    let before = worth_query_ops::OpsHome::new(&world.home)
        .diagnostics()
        .reading_stats();
    for _ in 0..2 {
        assert_eq!(world.home.save::<Report>(&pin, q).unwrap(), 2);
        assert_eq!(reports.take(), [0, 1, 2]);
        let after = worth_query_ops::OpsHome::new(&world.home)
            .diagnostics()
            .reading_stats();
        assert_eq!(after.admitted, before.admitted);
        assert_eq!(after.staged, 0);
    }
}

#[test]
fn shared_children_run_once_per_settlement_and_never_survive_reopen_behind_head() {
    let disk = RamDisk::new();
    let (world, reports) = reporting(&disk, &READABLE);
    let q = Band {
        shared: true,
        ..world.band(10)
    };
    let at = world.pin().commit();
    let reader = world.reader.principal();
    edit_ops(
        &world.author,
        vec![YardOp::SetGap {
            part: world.parts[2],
            gap: 37,
        }],
    );
    let check = |home: &Home<Yard>, reports: &Reports| {
        let pin = home
            .session(reader)
            .unwrap()
            .pin_at(worth_query_host::PinTarget::Commit(at))
            .unwrap();
        assert_eq!(home.save::<Report>(&pin, q).unwrap(), 1);
        assert_eq!(reports.take(), (0..=10).rev().collect::<Vec<_>>());
        assert_eq!(
            worth_query_ops::OpsHome::new(home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(home)
                .diagnostics()
                .reading_stats()
                .answer_bytes,
            0
        );
    };
    check(&world.home, &reports);
    check(&world.home, &reports);
    drop(world);
    let home = reports.install(settling(&disk, false)).open().unwrap().0;
    check(&home, &reports);
}

#[test]
fn a_parent_kept_over_an_equal_child_is_refused_with_that_childs_witness() {
    let (world, reports) = reporting(&RamDisk::new(), &READABLE);
    let [first, second, right] = world.parts;
    let q = world.band(1);
    assert_eq!(world.pin().once::<Report>(q).unwrap(), 1);
    assert_eq!(reports.take(), [1, 0]);
    let replacement = edit_ops(
        &world.author,
        vec![YardOp::ReplaceAndMeet {
            first,
            old_second: second,
            right,
            new_scope: APART.get(),
        }],
    )
    .parts[0];
    let pin = world.pin();
    assert_eq!(pin.once::<Report>(q).unwrap(), 1);
    assert_eq!(reports.take(), [0]);
    let posture = world.posture();
    edit_ops(
        &world.author,
        vec![YardOp::MoveScope {
            part: replacement,
            scope: DENIED.get(),
        }],
    );
    assert_eq!(world.posture(), posture);
    assert_eq!(pin.once::<Report>(q).unwrap(), 0);
    // The parent holds no witness of its own, so the leaf loses it first.
    assert_eq!(reports.take(), [0, 1]);
}

#[test]
fn an_equal_child_that_loses_its_witness_while_it_runs_is_not_handed_over() {
    let (world, reports) = reporting(&RamDisk::new(), &READABLE);
    let q = world.band(1);
    assert_eq!(world.pin().once::<Report>(q).unwrap(), 1);
    // The clash moves within its band.
    edit_ops(
        &world.author,
        vec![YardOp::SetGap {
            part: world.parts[2],
            gap: 8,
        }],
    );
    let (pin, posture) = (world.pin(), world.posture());
    let stats = || {
        let readings = worth_query_ops::OpsHome::new(&world.home)
            .diagnostics()
            .reading_stats();
        let hits = worth_query_ops::OpsHome::new(&world.home)
            .memo_stats()
            .unwrap()
            .hits;
        (hits, readings.answer_bytes, readings.staged)
    };
    let before = stats();
    assert_eq!(reports.take(), [1, 0]);
    let refused = (reports.hold).during(|| pin.once::<Report>(q), || world.place(1, DENIED));
    assert!(
        matches!(refused, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{refused:?}"
    );
    assert_eq!(reports.take(), [0]);
    assert_eq!(world.posture(), posture);
    assert_eq!((stats(), before.2), (before, 0));
}
