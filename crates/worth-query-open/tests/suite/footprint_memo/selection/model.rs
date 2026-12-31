use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

// An independent model of a single replaceable component. Every demand
// compares the warm answer to both the model and a newly built home.
#[derive(Clone, Copy)]
struct Kit {
    sku: u64,
    linked: bool,
    visible: bool,
}

impl Kit {
    fn answer(self) -> u64 {
        if self.linked && self.visible {
            self.sku
        } else {
            0
        }
    }

    fn scratch(self) -> u64 {
        let home = open(&RamDisk::new());
        let s = home.session(principal(&home, "owner", OWNER)).unwrap();
        let reader = principal(&home, "reader", if self.visible { VIEWER } else { &[] });
        let kit = edit(
            &s,
            vec![StockOp::SeedKitPair {
                child_sku: self.sku,
                linked: self.linked,
            }],
        )[0];
        demand(&home, &home.session(reader).unwrap(), kit).0
    }
}

fn demand(home: &Home<Stockroom>, s: &Session<Stockroom>, kit: Id) -> (u64, u64) {
    asked(home, s, Wanted::Kit(kit))
}

#[test]
fn seeded_actions_match_a_fresh_home_and_the_kit_model() {
    use crate::suite::fixture::budget;

    let (disk, interrupt) = (RamDisk::new(), Interrupt::default());
    let reopen = || {
        let one = MemoBudget::entries(std::num::NonZeroUsize::MIN);
        interrupted(&disk, config().memo_budget(one), &interrupt)
    };
    let mut home = reopen();
    let writer = principal(&home, "owner", OWNER);
    let reader = principal(&home, "reader", VIEWER);
    let seeded = edit(
        &home.session(writer).unwrap(),
        vec![
            StockOp::InsertItem { sku: 1 },
            StockOp::InsertItem { sku: 2 },
        ],
    );
    let (kit, mut child) = (seeded[0], seeded[1]);
    let mut model = Kit {
        sku: 2,
        linked: false,
        visible: true,
    };
    let mut seed = 1548_u64;
    let mut label = String::from("reader");
    for step in 0_u64..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let s = home.session(writer).unwrap();
        let value = step + 10;
        let op = (seed >> 32) % 10;
        match op {
            0 => {
                edit(
                    &s,
                    vec![StockOp::SetSku {
                        item: child,
                        sku: value,
                    }],
                );
                model.sku = value;
            }
            1 => {
                edit(
                    &s,
                    vec![StockOp::SetTare {
                        item: child,
                        tare: value,
                    }],
                );
            }
            2 => {
                if model.linked {
                    edit(
                        &s,
                        vec![StockOp::UnrelateKitLine {
                            from: kit,
                            to: child,
                        }],
                    );
                } else {
                    edit(
                        &s,
                        vec![StockOp::RelateKitLine {
                            from: kit,
                            to: child,
                        }],
                    );
                }
                model.linked = !model.linked;
            }
            3 => {
                let mut ops = Vec::new();
                if model.linked {
                    ops.push(StockOp::UnrelateKitLine {
                        from: kit,
                        to: child,
                    });
                }
                ops.push(StockOp::DeleteItem { item: child });
                ops.push(StockOp::InsertItem { sku: value });
                child = edit(&s, ops)[0];
                model.linked = false;
                model.sku = value;
            }
            4 => {
                if model.visible {
                    home.govern(|tx| {
                        tx.revoke(
                            GrantTarget::Scope(SCOPE),
                            worth_query_host::grant_named(label.as_bytes()),
                        )
                    })
                    .unwrap();
                } else {
                    label = format!("again-{step}");
                    grant(&home, (&label, reader), VIEWER, GrantTarget::Scope(SCOPE));
                }
                model.visible = !model.visible;
            }
            5 => {
                asked(&home, &s, Wanted::Exists(kit));
            }
            6 => {
                let cancel = CancellationSource::new();
                let job = s
                    .pin()
                    .unwrap()
                    .compute_job(budget(1000, 1 << 20), cancel.token())
                    .unwrap();
                *interrupt.lock().unwrap() = Some(cancel);
                let stopped = job.run(|ctx| {
                    ctx.ask::<Codes>(&Wanted::Interrupted(child, step))
                        .map(drop)
                });
                assert_eq!(
                    stopped.unwrap_err().interruption(),
                    Some(worth_query_host::Interruption::Cancelled)
                );
            }
            7 => {
                let branch = s.branches().create(&format!("fork-{step}")).unwrap();
                s.branches().switch(branch).unwrap();
                edit(
                    &s,
                    vec![StockOp::SetSku {
                        item: child,
                        sku: value,
                    }],
                );
                s.branches().switch(MAIN).unwrap();
                s.branches().merge_branch(branch, None, None).unwrap();
                model.sku = value;
            }
            8 => {
                edit(
                    &s,
                    vec![StockOp::SetSku {
                        item: child,
                        sku: value,
                    }],
                );
                s.history().undo(&s.branch_head().unwrap()).unwrap();
                assert_eq!(
                    demand(&home, &home.session(reader).unwrap(), kit).0,
                    model.answer()
                );
                s.history().redo(&s.branch_head().unwrap()).unwrap();
                model.sku = value;
            }
            _ => {
                drop(s);
                home.close().unwrap();
                drop(home);
                home = reopen();
            }
        }
        let session = home.session(reader).unwrap();
        let result = demand(&home, &session, kit);
        assert_eq!(result.0, model.answer(), "step {step} op {op}");
        assert_eq!(result.0, model.scratch(), "step {step} op {op}");
        assert_eq!(demand(&home, &session, kit), (model.answer(), 0));
        if op == 5 {
            assert_eq!(result.1, 1);
        }
    }
}
