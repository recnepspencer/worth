//! Count actual tree loads with a fresh checkpoint for each operation.
//! Running the three on one root could hide the scan behind a warm cache.
use super::*;
use std::io::Write;
use worth_home::ReplayActor;
use worth_relational::EffectState;

#[derive(Clone, Copy, Debug)]
enum Retirement {
    Cancel,
    Adopt,
    Delete,
}

fn loads(size: u64, operation: Retirement) -> u64 {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    home.act(MAIN, |tx| {
        for i in 0..size {
            tx.enqueue_effect(intent(i));
        }
        Ok(())
    })
    .unwrap();
    let preview = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (_, held) = home
        .act(preview, |tx| {
            tx.enqueue_effect(intent(size));
            Ok(())
        })
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    let branch = match operation {
        Retirement::Delete => preview,
        Retirement::Cancel | Retirement::Adopt => home.begin_gesture(MAIN, None).unwrap(),
    };
    if matches!(operation, Retirement::Adopt) {
        home.act(branch, |tx| Ok(label(tx, "edit", 1))).unwrap();
    }
    let start = home.tree_loads().unwrap();
    match operation {
        Retirement::Delete => home.delete_branch(branch, None, worth_home::DeleteNote::None),
        Retirement::Cancel => home.cancel_gesture(branch),
        Retirement::Adopt => home.adopt_gesture(branch, ReplayActor::System, None),
    }
    .unwrap();
    let work = home.tree_loads().unwrap() - start;
    drop(home);
    let home = open(&disk, schema(), &time);
    let state = home.effect(held.effects()[0]).unwrap().state();
    assert_eq!(
        state,
        if matches!(operation, Retirement::Delete) {
            EffectState::Cancelled
        } else {
            EffectState::Pending
        }
    );
    writeln!(
        std::io::stderr().lock(),
        "ledger={size} operation={operation:?} tree_loads={work}"
    )
    .unwrap();
    work
}

#[test]
fn retiring_a_cold_branch_only_loads_its_own_held_intents() {
    let samples = [Retirement::Cancel, Retirement::Adopt, Retirement::Delete]
        .map(|op| (op, [100, 1000].map(|size| loads(size, op))));
    for (operation, [small, large]) in samples {
        assert!(
            large <= small + 8,
            "{operation:?} small={small} large={large}"
        );
    }
}
