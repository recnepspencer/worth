//! Compare the same probes and keyed rows against strict serial execution.
use super::*;

fn bounds(a: f64, b: f64) -> SpatialBox<2> {
    SpatialBox::new([a, 0.0], [b, 1.0]).unwrap()
}

fn opening(disk: &RamDisk, dag: bool, calls: Calls) -> Home<Model> {
    let policy = if dag {
        ExecutionRequestPolicy::Automatic(8.try_into().unwrap())
    } else {
        ExecutionRequestPolicy::Serial
    };
    let builder = Home::<Model>::builder(RamMedia::new(disk), config().workers(policy));
    let builder = if dag {
        builder.footprint(Booking::AREA, |b| {
            let [a, c] = b.min();
            let [x, y] = b.max();
            Footprint::SpatialBox3D {
                min: [a, c, 0.],
                max: [x, y, 1.],
            }
        })
    } else {
        builder
    };
    builder
        .produce_rows::<Pocket, Booking>(move |r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            let area = r.field(id, Booking::AREA)?;
            let mut label = r.field(id, Booking::END)? as u64;
            let rank = r.rank()?.unwrap();
            calls.lock().unwrap().push(rank);
            for hit in r.probe_earlier::<Areas>(track, &IndexProbe::overlapping(area).unwrap())? {
                label += r.field(hit, Span::LABEL)?;
            }
            rows.put(
                b"span",
                Span {
                    area,
                    label,
                    track,
                    start: 0,
                    end: 10,
                },
            )?;
            Ok(label)
        })
        .open()
        .unwrap()
        .0
}

#[derive(Clone, Copy)]
enum EditKind {
    Move,
    Shrink,
    Pair,
    Single,
}
fn run(kind: EditKind, dag: bool, cold: bool) -> Vec<u64> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = opening(&disk, dag, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (items, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let boxes = match kind {
                EditKind::Move | EditKind::Shrink => vec![(1, 0., 5.), (7, 4., 6.)],
                EditKind::Pair => vec![(1, 0., 2.), (2, 1., 4.), (3, 3., 6.)],
                EditKind::Single => vec![(1, 0., 2.), (2, 1., 4.), (3, 3., 6.), (4, 1.5, 8.)],
            };
            let mut items = Vec::new();
            for (rank, a, b) in boxes {
                let mut row = booking(track, rank, 0, 1, a);
                row.area = bounds(a, b);
                items.push(d.insert(row)?);
            }
            Ok(items)
        })
        .and_then(Acted::executed)
        .unwrap();
    drop(s);
    let home = if cold {
        home.checkpoint().unwrap();
        drop(home);
        opening(&disk, dag, calls.clone())
    } else {
        home
    };
    let s = home.session(who).unwrap();
    calls.lock().unwrap().clear();
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| match kind {
            EditKind::Move | EditKind::Shrink => {
                let x = if matches!(kind, EditKind::Move) {
                    10.
                } else {
                    0.
                };
                d.set(items[0], Booking::AREA, bounds(x, x + 1.))?;
                d.set(items[1], Booking::END, 2)
            }
            EditKind::Pair => {
                d.set(items[0], Booking::END, 2)?;
                d.set(items[2], Booking::END, 3)
            }
            EditKind::Single => d.set(items[0], Booking::END, 2),
        })
        .and_then(Acted::executed)
        .unwrap();
    if dag {
        let report = receipt.derived();
        assert_eq!(report.speculated_attempted, 0);
        assert_eq!(report.footprint_updates, items.len());
        assert_eq!(report.dag_waves, items.len());
        assert_eq!(calls.lock().unwrap().len(), items.len());
    }
    let pin = s.pin().unwrap();
    items
        .into_iter()
        .map(|id| pin.produced::<Pocket, _>(id).unwrap().unwrap())
        .collect()
}

fn differential(kind: EditKind, expected: &[u64]) {
    for cold in [false, true] {
        let serial = run(kind, false, cold);
        assert_eq!(serial, expected);
        assert_eq!(run(kind, true, cold), serial);
    }
}
#[test]
fn moving_a_box_away_releases_its_previous_reader_after_retraction() {
    differential(EditKind::Move, &[1, 2]);
}
#[test]
fn shrinking_a_box_orders_readers_of_its_removed_region() {
    differential(EditKind::Shrink, &[1, 2]);
}
#[test]
fn editing_both_ends_waits_for_the_clean_intermediate() {
    differential(EditKind::Pair, &[2, 3, 6]);
}
#[test]
fn a_forked_wake_waits_for_the_newly_dirty_middle_reader() {
    differential(EditKind::Single, &[2, 3, 4, 10]);
}
