use super::*;
use worth_query_host::SnapshotRead;
use worth_value::Footprint;

fn extent(floor: u64, min: [f64; 3], max: [f64; 3]) -> worth_value::FootprintBounds {
    Footprint::SpatialBox3D {
        scope: Some(floor),
        min,
        max,
    }
    .referencing([])
    .lanes()
    .next()
    .unwrap()
    .1
}

pub(super) fn observe(floor: u64, min: [f64; 3], max: [f64; 3]) -> [(&'static str, u64); 7] {
    let calls = Calls::default();
    let home = open(&RamDisk::new(), calls.clone());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let room = edit(&s, |d| {
        let building = d.insert(Building { address: 1 })?;
        d.insert(Display { building, floor: 1 })?;
        d.insert(Room {
            building,
            floor,
            area: cube(50.),
        })
    });
    assert_eq!(memo(&home, &s, 1), (0, 1));
    assert_eq!(memo(&home, &s, 1), (0, 0));
    assert_eq!(std::mem::take(&mut *calls.lock().unwrap()), [1]);
    let area = SpatialBox::new(min, max).unwrap();
    // Publish the second stage's exact answer after the first moves the room.
    // A racing commit could retry on a grid-only hit even for an exact miss.
    let mut published = None;
    edit(&s, |d| {
        d.edit_ordered(
            &[false, true],
            |v, &read| {
                if read {
                    Ok::<_, Error>(Some(v.probe::<Rooms>(&probe(1))?.len() as u64))
                } else {
                    Ok(None)
                }
            },
            |w, answer| {
                if let Some(count) = answer {
                    published = Some(count);
                    Ok(())
                } else {
                    w.set(room, Room::AREA, area)
                }
            },
        )
    });
    let direct = s.pin().unwrap().probe::<Rooms>(&probe(1)).unwrap();
    let (answer, runs) = memo(&home, &s, 1);
    let wakes = calls.lock().unwrap().len() as u64;
    let meets = extent(1, [0.; 3], [10.; 3]).meets(extent(floor, min, max));
    [
        ("direct probe", direct.len() as u64),
        ("live wake", wakes),
        ("memo recheck", runs),
        ("memo answer", answer),
        ("published predicate", published.unwrap()),
        ("footprint", u64::from(meets)),
        (
            "declared box",
            u64::from(floor == 1 && cube(0.).intersects(&area)),
        ),
    ]
}
