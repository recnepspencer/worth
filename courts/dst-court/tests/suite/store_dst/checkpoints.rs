//! Checkpoints that retire unreachable pages, crashing at seeded media
//! operations: each must publish whole or not at all.

use dst_court::{Rng, Trace};
use worth_store::{PageRef, RootPin};

use super::model::{Model, Published};
use super::{crashed, pick_page, Crashed, Process};

pub(super) fn checkpoint(
    process: &mut Process,
    model: &mut Model,
    rng: &mut Rng,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Crashed> {
    let mut roots = Vec::new();
    for _ in 0..rng.below(4) {
        if !model.live.is_empty() {
            let root = pick_page(model, rng);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    let store = &process.store;
    let last = store.last_lsn().get();
    let through = model
        .published
        .lsn
        .max(last.saturating_sub(rng.below(3)))
        .min(last);
    let pinned: Vec<PageRef> = process.roots.iter().map(RootPin::root).collect();
    let reclaim = rng.below(2) == 0;
    let (table, retired) = if reclaim {
        model.plan(&roots, &pinned)
    } else {
        (model.live.clone(), 0)
    };
    trace.op(
        step,
        format_args!(
            "checkpoint(reclaim={reclaim}) roots={roots:?} through={through} (last {last}) pinned={pinned:?}"
        ),
    );
    model.candidate = Some(Published {
        lsn: through,
        roots: roots.clone(),
        table: table.clone(),
    });
    let receipt = crashed(
        if reclaim {
            store.reclaim_pages(&roots, worth_store::Lsn::new(through))
        } else {
            store.checkpoint(&roots, worth_store::Lsn::new(through))
        },
        "checkpoint",
    )?;
    assert_eq!(receipt.lsn.get(), through, "checkpoint cut");
    assert_eq!(
        receipt.retired_pages, retired,
        "reclaim={reclaim}: retired pages match model"
    );
    model.candidate = None;
    model.published = Published {
        lsn: through,
        roots,
        table: table.clone(),
    };
    model.live = table;
    // Sealing made every record so far durable.
    let epoch = model.epoch;
    let issued: Vec<(u32, u64)> = model
        .issued
        .keys()
        .filter(|(e, lsn)| *e == epoch && *lsn <= last)
        .copied()
        .collect();
    model.durable.extend(issued);
    process.pending.clear();
    Ok(())
}
