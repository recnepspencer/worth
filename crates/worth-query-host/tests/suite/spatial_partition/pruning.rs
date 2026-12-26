//! Exercise the public operator selection across a hit and a bin-only miss.
use super::*;
use std::io::Write;

#[test]
fn owned_grid_counts_raw_candidates_and_exact_hits_per_subject() {
    for (start, step, width) in [(-0.999, 0.004, 0.002), (0., 20., 10.)] {
        let area = |i| {
            let low = start + f64::from(i) * step;
            SpatialBox::new([low; 3], [low + width; 3]).unwrap()
        };
        let query = area(250);
        let home = open_at(&RamDisk::new(), Calls::default(), query);
        let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let display = edit(&session, |d| {
            let building = d.insert(Building { address: 1 })?;
            for i in 0..500 {
                d.insert(Room {
                    building,
                    floor: 1,
                    area: area(i * 137 % 500),
                })?;
            }
            let near = query.max().map(f64::next_up);
            d.insert(Room {
                building,
                floor: 2,
                area: SpatialBox::new(near, near).unwrap(),
            })?;
            d.insert(Display { building, floor: 0 })
        });
        let diagnostics = home.diagnostics();
        let sample = |subject| diagnostics.settlement_stats::<Count>(subject).unwrap();
        let subject = Some(display.id());
        for (floor, expected) in [(1, 1), (2, 0)] {
            let before = sample(subject);
            let all = sample(None);
            edit(&session, |d| d.set(display, Display::FLOOR, floor));
            let work = sample(subject).since(before);
            writeln!(
                std::io::stdout().lock(),
                "width={width} floor={floor} {work:?}"
            )
            .unwrap();
            assert_eq!(sample(None).since(all), work);
            assert_eq!(work.executions, 1);
            assert_eq!(work.probe_hits, expected);
            assert_eq!(
                session
                    .pin()
                    .unwrap()
                    .produced::<Count, _>(display)
                    .unwrap(),
                Some(expected)
            );
            assert!((1..=8).contains(&work.probe_candidates));
        }
    }
}
