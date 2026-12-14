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
fn named_reference_orders_disjoint_roots_and_swallowed_wait_still_refuses() {
    assert_eq!(carry(true).unwrap(), (2, 50));
    assert!(matches!(carry(false), Err(Error::FootprintViolation)));
}

#[test]
fn later_layer_cannot_consume_an_already_materialized_sibling_output() {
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
        d.set(last, Entry::CARRY, Some(first))
    });
    assert!(matches!(result, Err(Error::FootprintViolation)));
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
    s.history().undo().unwrap();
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
        None => builder,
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
        assert_eq!(receipt.derived().speculated_attempted, 0);
    }
    let pin = s.pin().unwrap();
    items
        .into_iter()
        .map(|id| pin.produced::<Posted, _>(id).unwrap().unwrap())
        .collect()
}

#[test]
fn enabling_footprints_restores_the_clean_carry_between_edited_endpoints() {
    let serial = upgraded_chain(None, None);
    assert_eq!(serial, [10, 12, 42]);
    assert_eq!(upgraded_chain(None, Some(2)), serial);
}

#[test]
fn changing_the_projection_version_replaces_stale_clean_postings() {
    assert_eq!(upgraded_chain(Some(1), Some(2)), [10, 12, 42]);
}
