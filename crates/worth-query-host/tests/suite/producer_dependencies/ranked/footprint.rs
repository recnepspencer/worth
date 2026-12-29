use super::*;
use worth_query_decl::Footprint;

fn carry(named: bool) -> Result<(usize, u64), Error> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Entry::CARRY, move |source| {
            Footprint::Keys(Vec::new()).referencing(source.filter(|_| named).map(|e| e.id()))
        })
        .produce::<Posted, Entry>(|r, id| {
            let mut amount = r.field(id, Entry::AMOUNT)?;
            if let Some(source) = r.field(id, Entry::CARRY)? {
                // The tracked wait survives even a callback swallowing the error.
                if let Ok(Some(prior)) = r.produced::<Posted, _>(source) {
                    amount += prior;
                }
            }
            Ok(amount)
        })
        .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
        .open()?
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (last, receipt) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            let first = d.insert(entry(account, 1, 20))?;
            let last = d.insert(entry(account, 2, 30))?;
            d.set(last, Entry::CARRY, Some(first))?;
            Ok(last)
        })?
        .executed()?;
    Ok((
        receipt.derived().dag_waves,
        s.pin()?.produced::<Posted, _>(last)?.unwrap(),
    ))
}

#[test]
fn a_swallowed_wait_discovers_the_same_balance_as_a_named_reference() {
    assert_eq!(carry(true).unwrap(), (2, 50));
    // The first layer blocks and the writer finishes its second layer before the retry.
    assert_eq!(carry(false).unwrap(), (3, 50));
}

#[test]
fn later_layer_retries_a_read_of_an_already_materialized_sibling_output() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Entry::POSITION, |r| Footprint::Keys(vec![r]))
        .produce::<Posted, Entry>(|r, id| r.field(id, Entry::AMOUNT))
        .produce::<Statement, Entry>(|r, id| {
            let source = r.field(id, Entry::CARRY)?.unwrap_or(id);
            Ok(vec![r.produced::<Posted, _>(source)?.unwrap()])
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let result = s.act::<Write, _>(Run::Fresh, who, None, |d| {
        let account = d.insert(Account { number: 1 })?;
        let first = d.insert(entry(account, 1, 20))?;
        let last = d.insert(entry(account, 2, 30))?;
        d.set(last, Entry::CARRY, Some(first))?;
        Ok(last)
    });
    let (id, receipt) = result.unwrap().executed().unwrap();
    assert_eq!(receipt.derived().dag_waves, 2);
    assert_eq!(
        s.pin().unwrap().produced::<Statement, _>(id).unwrap(),
        Some(vec![20])
    );
}

#[test]
fn undoing_the_only_bridge_releases_disjoint_endpoints_together() {
    let home = Home::<Ledger>::builder(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .footprint(Entry::POSITION, |r| Footprint::Interval {
        low: r as i64,
        high: r as i64 + 1,
    })
    .produce::<Posted, Entry>(|r, id| r.field(id, Entry::AMOUNT))
    .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((account, left, right), _) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            Ok((
                account,
                d.insert(entry(account, 1, 3))?,
                d.insert(entry(account, 3, 7))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    s.act::<Write, _>(Run::Fresh, who, None, |d| d.insert(entry(account, 2, 5)))
        .and_then(Acted::executed)
        .unwrap();
    s.history().undo(&s.expected_head().unwrap()).unwrap();
    let (_, receipt) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.set(left, Entry::AMOUNT, 4)?;
            d.set(right, Entry::AMOUNT, 8)
        })
        .and_then(Acted::executed)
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
    let builder = Home::<Ledger>::builder(RamMedia::new(disk), config().workers(policy));
    let builder = match version {
        // v2-guard: global-footprint compare the ledger against a fully ordered reference
        None => builder.footprint(Entry::POSITION, |_| Footprint::All),
        Some(1) => builder.footprint(Entry::POSITION, |r| Footprint::Keys(vec![r])),
        Some(v) => builder.footprint_versioned(Entry::POSITION, v, |r| Footprint::Interval {
            low: r as i64,
            high: r as i64 + 1,
        }),
    };
    builder
        .produce::<Posted, Entry>(|r, id| {
            let mut amount = r.field(id, Entry::AMOUNT)?;
            if let Some(prior) = r.field(id, Entry::CARRY)? {
                amount += r.produced::<Posted, _>(prior)?.unwrap();
            }
            Ok(amount)
        })
        .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0
}

fn upgraded_chain(before: Option<u64>, after: Option<u64>) -> Vec<u64> {
    let disk = RamDisk::new();
    let home = chain(&disk, before);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (account, _) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| d.insert(Account { number: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    let mut items = Vec::new();
    // Separate births also allow an older point projection, whose
    // persisted middle posting would no longer reach either endpoint.
    for position in 1..=3 {
        let (id, _) = s
            .act::<Write, _>(Run::Fresh, who, None, |d| {
                let mut row = entry(account, position, position);
                row.carry = items.last().copied();
                d.insert(row)
            })
            .and_then(Acted::executed)
            .unwrap();
        items.push(id);
    }
    home.checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = chain(&disk, after);
    let s = home.session(who).unwrap();
    let (_, receipt) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.set(items[0], Entry::AMOUNT, 10)?;
            d.set(items[2], Entry::AMOUNT, 30)
        })
        .and_then(Acted::executed)
        .unwrap();
    if after.is_some() {
        assert_eq!(receipt.derived().dag_waves, 3);
    }
    let pin = s.pin().unwrap();
    items
        .into_iter()
        .map(|id| pin.produced::<Posted, _>(id).unwrap().unwrap())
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
    let builder = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config());
    let builder = if hinted {
        builder.footprint(Entry::POSITION, |pos| Footprint::Keys(vec![pos]))
    } else {
        // v2-guard: global-footprint compare the ledger against a fully ordered reference
        builder.footprint(Entry::POSITION, |_| Footprint::All)
    };
    let home = builder
        .produce::<Posted, Entry>(|r, id| r.field(id, Entry::AMOUNT))
        .produce::<Statement, Entry>(move |r, id| {
            log.lock().unwrap().push(r.rank()?.unwrap());
            let mut path = vec![r.produced::<Posted, _>(id)?.unwrap()];
            let mut next = r.field(id, Entry::CARRY)?;
            while let Some(hop) = next {
                let previous = r.produced::<Statement, _>(hop)?.unwrap();
                path.push(previous[0]);
                next = r.field(hop, Entry::CARRY)?;
            }
            Ok(path)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((first, last), _) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            let first = d.insert(entry(account, 1, 1))?;
            let mut last = first;
            for rank in [2, 4, 5, 6] {
                let mut row = entry(account, rank, rank);
                row.carry = Some(last);
                last = d.insert(row)?;
            }
            d.insert(entry(account, 3, 99))?;
            Ok((first, last))
        })
        .and_then(Acted::executed)
        .unwrap();
    let read = || {
        s.pin()
            .unwrap()
            .produced::<Statement, _>(last)
            .unwrap()
            .unwrap()
    };
    let mut path = read();
    assert_eq!(path, [6, 5, 4, 2, 1]);
    let attempts = std::mem::take(&mut *calls.lock().unwrap());
    if hinted {
        for hop in [2, 4, 5, 6] {
            assert!(attempts.iter().filter(|&&rank| rank == hop).count() > 1);
        }
    }
    s.act::<Write, _>(Run::Fresh, who, None, |d| d.set(first, Entry::AMOUNT, 17))
        .and_then(Acted::executed)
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
