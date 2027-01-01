use super::*;
use edits::{opening, Visits};
use worth_query_host::SnapshotRead;

use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::ProducerStats;

#[test]
fn canonical_counts_exclude_wave_verification_and_historical_inspection() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Visits::default();
    let home = opening(&disk, true, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let initial = diagnostics.settlement_stats::<Pocket>(None)?;
    let (seeded, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                TimetableOp::InsertTrack {
                    scope: None,
                    calendar: 1,
                    support: 1,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 1,
                    start: 0,
                    end: 2,
                    area: area(1.),
                    marker: false,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 2,
                    start: 0,
                    end: 3,
                    area: area(9.),
                    marker: false,
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    let (a, b) = (seeded.bookings[0], seeded.bookings[1]);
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
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                TimetableOp::SetBookingArea {
                    booking: a,
                    area: area(2.),
                },
                TimetableOp::SetBookingArea {
                    booking: b,
                    area: area(8.),
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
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
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    let home = opening(&disk, true, calls.clone());
    let s = home.session(who)?;
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let sample = || diagnostics.settlement_stats::<Pocket>(Some(b.id()));
    let before = sample()?;
    s.act(Edit::one(TimetableOp::SetBookingArea {
        booking: a,
        area: area(3.),
    }))?;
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
    s.pin_at(worth_query_host::PinTarget::Commit(previous))?
        .impact(
            b,
            Booking::AREA,
            worth_query_ops::CausalBudget {
                max_depth: 4,
                max_nodes: 5,
            },
        )?;
    assert!(!calls.lock().unwrap().is_empty());
    // The inspection settled a private copy, which lands nothing.
    let mut inspected = ProducerStats {
        settlement: worth_relational::SettlementCounts {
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
    let home =
        worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Pocket>(move |reads, id, _| {
                let track = reads.read_field(id, Booking::TRACK)?;
                if let Some(pin) = outer.get().and_then(Weak::upgrade) {
                    let _ = pin.view(track);
                }
                Ok(reads.read_field(id, Booking::POSITION)?)
            })
            .open()?
            .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let seeded = s.act(Edit::one(TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }))?;
    let track = seeded.tracks[0];
    let pin = Arc::new(s.pin()?);
    assert!(captured.set(Arc::downgrade(&pin)).is_ok());
    let insert = || {
        s.observe_publication(|session| session.act(Edit::one(booking_op(track, 1, 0, 2, 1.))))
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .map(|(out, r)| (out.bookings[0], r))
    };
    let refused = insert().err().map(worth_query_host::Error::from);
    assert!(
        matches!(
            refused.as_ref()
                .map(worth_query_runtime::error_inner),
            Some(worth_query_runtime::ErrorInner::ProducerDefect {
                defect: worth_relational::ProducerDefect::Undeclared,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(pin.view(track)?.calendar, 1);
    assert_eq!(s.pin()?.commit(), pin.commit());
    drop(pin);
    let (id, _) = insert()?;
    assert_eq!(s.pin()?.output::<Pocket>(id)?, Some(1));
    Ok(())
}

#[test]
fn parallel_ranked_chains_do_not_repeat_disjoint_invalidations() -> Result<(), Error> {
    let calls = Visits::default();
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Model>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
    .bind_row_producer::<Pocket>(move |r, id, rows| {
        let area = r.read_field(id, Booking::AREA)?;
        Ok(edits::reserve(r, id, rows, area, &calls)?)
    })
    .open()?
    .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let seeded = s.act(Edit::ops(vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 1,
            start: 0,
            end: 2,
            area: area(1.),
            marker: false,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 2,
            start: 0,
            end: 3,
            area: area(4.),
            marker: false,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 3,
            start: 0,
            end: 4,
            area: area(9.),
            marker: false,
        },
    ]))?;
    let (a, b, c) = (seeded.bookings[0], seeded.bookings[1], seeded.bookings[2]);
    let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
    let sample = |id| stats.settlement_stats::<Pocket>(Some(id));
    let before = sample(c.id())?;
    let total = stats.settlement_stats::<Pocket>(None)?;
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                TimetableOp::SetBookingArea {
                    booking: a,
                    area: area(2.),
                },
                TimetableOp::SetBookingArea {
                    booking: b,
                    area: area(5.),
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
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
