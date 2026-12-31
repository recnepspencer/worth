use super::*;
use edits::{opening, Visits};
use worth_query_host::ProducerStats;
use worth_query_host::SnapshotRead;

#[test]
fn canonical_counts_exclude_wave_verification_and_historical_inspection() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Visits::default();
    let home = opening(&disk, true, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let diagnostics = home.diagnostics();
    let initial = diagnostics.settlement_stats::<Pocket>(None)?;
    let ((a, b), receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((
                d.insert(booking(track, 1, 0, 2, 1.))?,
                d.insert(booking(track, 2, 0, 3, 9.))?,
            ))
        })?
        .executed()?;
    assert_eq!(receipt.derived().dag_waves, 1);
    let wave = diagnostics
        .settlement_stats::<Pocket>(None)?
        .since(initial)
        .unwrap();
    assert_eq!(
        (wave.settlement.executions, wave.settlement.footprint_skips),
        (2, 0)
    );
    let sample = |id| diagnostics.settlement_stats::<Pocket>(Some(id));
    let left = sample(a.id())?;
    let right = sample(b.id())?;
    let (_, edit) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(a, Booking::AREA, area(2.))?;
            d.set(b, Booking::AREA, area(8.))
        })?
        .executed()?;
    assert_eq!(edit.derived().dag_waves, 1);
    for delta in [
        sample(a.id())?.since(left).unwrap(),
        sample(b.id())?.since(right).unwrap(),
    ] {
        assert_eq!(
            (
                delta.settlement.executions,
                delta.settlement.footprint_skips
            ),
            (1, 0)
        );
    }
    let previous = s.pin()?.commit();
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = opening(&disk, true, calls.clone());
    let s = home.session(who)?;
    let diagnostics = home.diagnostics();
    let sample = || diagnostics.settlement_stats::<Pocket>(Some(b.id()));
    let before = sample()?;
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(a, Booking::AREA, area(3.)))?
        .executed()?;
    let delta = sample()?.since(before).unwrap();
    assert_eq!(
        (
            delta.settlement.executions,
            delta.settlement.footprint_skips
        ),
        (0, 1)
    );
    calls.lock().unwrap().clear();
    let before = sample()?;
    s.pin_at(previous)?.impact(
        b,
        Booking::AREA,
        worth_query_host::CausalBudget {
            max_depth: 4,
            max_nodes: 5,
        },
    )?;
    assert!(!calls.lock().unwrap().is_empty());
    // The inspection settled a private copy, which lands nothing.
    let mut inspected = ProducerStats {
        settlement: worth_query_host::SettlementCounts {
            preview_executions: 1,
            ..Default::default()
        },
        ..ProducerStats::default()
    };
    inspected.settlement.attempts.rehearsal.executions = 1;
    assert_eq!(sample()?.since(before).unwrap(), inspected);
    Ok(())
}

#[test]
fn registered_producer_refuses_outer_pin_and_recovers() -> Result<(), Error> {
    use std::sync::{OnceLock, Weak};
    use worth_query_host::PinnedSnapshot;
    let captured = Arc::new(OnceLock::<Weak<PinnedSnapshot<Model>>>::new());
    let outer = captured.clone();
    let home = Home::<Model>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce_rows::<Pocket>(move |reads, id, _| {
            let track = reads.field(id, Booking::TRACK)?;
            if let Some(pin) = outer.get().and_then(Weak::upgrade) {
                let _ = pin.view(track);
            }
            Ok(reads.field(id, Booking::POSITION)?)
        })
        .open()?
        .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (track, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 1,
            })
        })?
        .executed()?;
    let pin = Arc::new(s.pin()?);
    assert!(captured.set(Arc::downgrade(&pin)).is_ok());
    let insert = || {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(track, 1, 0, 2, 1.))
        })
        .and_then(Acted::executed)
    };
    let refused = insert().err();
    assert!(
        matches!(
            &refused,
            Some(Error::ProducerDefect {
                defect: worth_query_host::ProducerDefect::Undeclared,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(pin.view(track)?.calendar, 1);
    assert_eq!(s.pin()?.commit(), pin.commit());
    drop(pin);
    let (id, _) = insert()?;
    assert_eq!(s.pin()?.produced::<Pocket>(id)?, Some(1));
    Ok(())
}

#[test]
fn parallel_ranked_chains_do_not_repeat_disjoint_invalidations() -> Result<(), Error> {
    let calls = Visits::default();
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    let home = Home::<Model>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Booking::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Pocket>(move |r, id, rows| {
            let area = r.field(id, Booking::AREA)?;
            Ok(edits::reserve(r, id, rows, area, &calls)?)
        })
        .open()?
        .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let ((a, b, c), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((
                d.insert(booking(track, 1, 0, 2, 1.))?,
                d.insert(booking(track, 2, 0, 3, 4.))?,
                d.insert(booking(track, 3, 0, 4, 9.))?,
            ))
        })?
        .executed()?;
    let stats = home.diagnostics();
    let sample = |id| stats.settlement_stats::<Pocket>(Some(id));
    let before = sample(c.id())?;
    let total = stats.settlement_stats::<Pocket>(None)?;
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(a, Booking::AREA, area(2.))?;
            d.set(b, Booking::AREA, area(5.))
        })?
        .executed()?;
    assert_eq!(receipt.derived().dag_nodes_executed, 2);
    assert_eq!(
        stats
            .settlement_stats::<Pocket>(None)?
            .since(total)
            .unwrap()
            .settlement
            .executions,
        2
    );
    let delta = sample(c.id())?.since(before).unwrap();
    assert_eq!(
        (
            delta.settlement.executions,
            delta.settlement.footprint_skips
        ),
        (0, 2)
    );
    Ok(())
}
