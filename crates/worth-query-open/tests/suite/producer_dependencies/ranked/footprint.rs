use super::*;
use worth_query_decl::lowering::Footprint;
use worth_query_host::SnapshotRead;

fn carry(named: bool) -> Result<(usize, u64), Error> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Ledger>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_footprint(Entry::CARRY, 1, move |source| {
        Footprint::Keys(Vec::new()).referencing(source.filter(|_| named).map(|e| e.id()))
    })
    .bind_producer::<Posted>(|r, id| {
        let mut amount = r.read_field(id, Entry::AMOUNT)?;
        if let Some(source) = r.read_field(id, Entry::CARRY)? {
            // The tracked wait survives even a callback swallowing the error.
            if let Ok(Some(prior)) = r.earlier().output::<Posted>(source) {
                amount += prior;
            }
        }
        Ok(amount)
    })
    .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
    .open()?
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (out, receipt) = s
        .observe_publication(|session| {
            session.act(Write {
                ops: worth_query_decl::BoundedVec::new(vec![
                    LedgerOp::InsertAccount { number: 1 },
                    LedgerOp::InsertEntryOnLastAccount {
                        position: 1,
                        amount: 20,
                        carry_last: false,
                    },
                    LedgerOp::InsertEntryOnLastAccount {
                        position: 2,
                        amount: 30,
                        carry_last: true,
                    },
                ])
                .unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    let last = out.entries[1];
    Ok((
        receipt.derived().dag_waves,
        s.pin()?.output::<Posted>(last)?.unwrap(),
    ))
}

#[test]
fn a_swallowed_wait_discovers_the_same_balance_as_a_named_reference() {
    assert_eq!(carry(true).unwrap(), (4, 50));
    // A discovered wait overlaps the first posting. Both ranks publish two levels.
    assert_eq!(carry(false).unwrap(), (4, 50));
}

#[test]
fn later_layer_retries_a_read_of_an_already_materialized_sibling_output() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Ledger>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_footprint(Entry::POSITION, 1, |r| Footprint::Keys(vec![r]))
    .bind_producer::<Posted>(|r, id| Ok(r.read_field(id, Entry::AMOUNT)?))
    .bind_producer::<Statement>(|r, id| {
        let source = r.read_field(id, Entry::CARRY)?.unwrap_or(id);
        Ok(vec![r.output::<Posted>(source)?.unwrap()])
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let result = s.observe_publication(|s| {
        s.act(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 1,
                    amount: 20,
                    carry_last: false,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 2,
                    amount: 30,
                    carry_last: true,
                },
            ])
            .unwrap(),
        })
    });
    let (out, receipt) = result.unwrap();
    let receipt = receipt.unwrap();
    let id = out.entries[1];
    assert_eq!(receipt.derived().dag_waves, 2);
    assert_eq!(
        s.pin().unwrap().output::<Statement>(id).unwrap(),
        Some(vec![20])
    );
}

#[test]
fn undoing_the_only_bridge_releases_disjoint_endpoints_together() {
    let home = worth_query_open::HomeBuilder::<Ledger>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .bind_footprint(Entry::POSITION, 1, |r| Footprint::Interval {
        low: r as i64,
        high: r as i64 + 1,
    })
    .bind_producer::<Posted>(|r, id| Ok(r.read_field(id, Entry::AMOUNT)?))
    .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let out = s
        .act(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 1,
                    amount: 3,
                    carry_last: false,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 3,
                    amount: 7,
                    carry_last: false,
                },
            ])
            .unwrap(),
        })
        .unwrap();
    let (account, left, right) = (out.accounts[0], out.entries[0], out.entries[1]);
    s.act(Write::one(LedgerOp::InsertEntry {
        account,
        position: 2,
        amount: 5,
        carry: None,
    }))
    .unwrap();
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Write {
                ops: worth_query_decl::BoundedVec::new(vec![
                    LedgerOp::SetAmount {
                        entry: left,
                        amount: 4,
                    },
                    LedgerOp::SetAmount {
                        entry: right,
                        amount: 8,
                    },
                ])
                .unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(
        (
            receipt.derived().dag_waves,
            receipt.derived().footprint_updates
        ),
        (1, 2)
    );
}

fn chain(disk: &RamDisk, version: Option<u64>) -> Home<Ledger> {
    let policy = if version.is_some() {
        ExecutionRequestPolicy::Automatic(8.try_into().unwrap())
    } else {
        ExecutionRequestPolicy::Serial
    };
    let builder =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config().workers(policy));
    let builder = match version {
        // v2-guard: global-footprint compare the ledger against a fully ordered reference
        None => builder.bind_footprint(Entry::POSITION, 1, |_| Footprint::All),
        Some(1) => builder.bind_footprint(Entry::POSITION, 1, |r| Footprint::Keys(vec![r])),
        Some(v) => builder.bind_footprint(Entry::POSITION, v, |r| Footprint::Interval {
            low: r as i64,
            high: r as i64 + 1,
        }),
    };
    builder
        .bind_producer::<Posted>(|r, id| {
            let mut amount = r.read_field(id, Entry::AMOUNT)?;
            if let Some(prior) = r.read_field(id, Entry::CARRY)? {
                amount += r.earlier().output::<Posted>(prior)?.unwrap();
            }
            Ok(amount)
        })
        .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0
}

fn upgraded_chain(before: Option<u64>, after: Option<u64>) -> Vec<u64> {
    let disk = RamDisk::new();
    let home = chain(&disk, before);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let out = s
        .act(Write::one(LedgerOp::InsertAccount { number: 1 }))
        .unwrap();
    let account = out.accounts[0];
    let mut items = Vec::new();
    // Separate births also allow an older point projection, whose
    // persisted middle posting would no longer reach either endpoint.
    for position in 1..=3 {
        let out = s
            .act(Write::one(LedgerOp::InsertEntry {
                account,
                position,
                amount: position,
                carry: items.last().copied(),
            }))
            .unwrap();
        items.push(out.entries[0]);
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = chain(&disk, after);
    let s = home.session(who).unwrap();
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Write {
                ops: worth_query_decl::BoundedVec::new(vec![
                    LedgerOp::SetAmount {
                        entry: items[0],
                        amount: 10,
                    },
                    LedgerOp::SetAmount {
                        entry: items[2],
                        amount: 30,
                    },
                ])
                .unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    if after.is_some() {
        assert_eq!(receipt.derived().dag_waves, 3);
    }
    let pin = s.pin().unwrap();
    items
        .into_iter()
        .map(|id| pin.output::<Posted>(id).unwrap().unwrap())
        .collect()
}

#[test]
fn replacing_a_shared_footprint_restores_the_clean_carry_between_edited_endpoints() {
    let serial = upgraded_chain(None, None);
    assert_eq!(serial, [10, 12, 42]);
    assert_eq!(upgraded_chain(None, Some(2)), serial);
}

#[test]
fn changing_the_projection_version_replaces_stale_clean_postings() {
    assert_eq!(upgraded_chain(Some(1), Some(2)), [10, 12, 42]);
}

/// Follow the actual next-hop links, including a skipped rank. No route
/// declares the path and no producer enumerates a partition.
fn route(hinted: bool) -> Vec<u8> {
    use std::sync::{Arc, Mutex};
    let calls = Arc::<Mutex<Vec<u64>>>::default();
    let log = calls.clone();
    let builder =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config());
    let builder = if hinted {
        builder.bind_footprint(Entry::POSITION, 1, |pos| Footprint::Keys(vec![pos]))
    } else {
        // v2-guard: global-footprint compare the ledger against a fully ordered reference
        builder.bind_footprint(Entry::POSITION, 1, |_| Footprint::All)
    };
    let home = builder
        .bind_producer::<Posted>(|r, id| Ok(r.read_field(id, Entry::AMOUNT)?))
        .bind_producer::<Statement>(move |r, id| {
            log.lock().unwrap().push(r.rank()?.unwrap());
            let mut path = vec![r.output::<Posted>(id)?.unwrap()];
            let mut next = r.read_field(id, Entry::CARRY)?;
            while let Some(hop) = next {
                let previous = r.earlier().output::<Statement>(hop)?.unwrap();
                path.push(previous[0]);
                next = r.read_field(hop, Entry::CARRY)?;
            }
            Ok(path)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let out = s
        .act(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 1,
                    amount: 1,
                    carry_last: false,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 2,
                    amount: 2,
                    carry_last: true,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 4,
                    amount: 4,
                    carry_last: true,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 5,
                    amount: 5,
                    carry_last: true,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 6,
                    amount: 6,
                    carry_last: true,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 3,
                    amount: 99,
                    carry_last: false,
                },
            ])
            .unwrap(),
        })
        .unwrap();
    let (first, last) = (out.entries[0], out.entries[4]);
    let read = || s.pin().unwrap().output::<Statement>(last).unwrap().unwrap();
    let mut path = read();
    assert_eq!(path, [6, 5, 4, 2, 1]);
    let attempts = std::mem::take(&mut *calls.lock().unwrap());
    if hinted {
        for hop in [2, 4, 5, 6] {
            assert!(attempts.iter().filter(|&&rank| rank == hop).count() > 1);
        }
    }
    s.act(Write::one(LedgerOp::SetAmount {
        entry: first,
        amount: 17,
    }))
    .unwrap();
    let mut visited = calls.lock().unwrap().clone();
    visited.sort_unstable();
    visited.dedup();
    assert_eq!(visited, [1, 2, 4, 5, 6]);
    path.extend(read());
    path.into_iter().flat_map(u64::to_le_bytes).collect()
}

#[test]
fn four_discovered_hops_match_serial_and_skip_an_unrelated_route() {
    assert_eq!(route(true), route(false));
}
