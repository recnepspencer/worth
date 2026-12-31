//! Exercise the public operator selection across a hit and a bin-only miss.
use super::*;
use std::io::Write;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;
use worth_relational::Aabb;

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
        let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
        let sample = |subject| diagnostics.settlement_stats::<Count>(subject).unwrap();
        let subject = Some(display.id());
        for (floor, expected) in [(1, 1), (2, 0)] {
            let before = sample(subject);
            let all = sample(None);
            edit(&session, |d| d.set(display, Display::FLOOR, floor));
            let work = sample(subject).since(before).unwrap();
            writeln!(
                std::io::stdout().lock(),
                "width={width} floor={floor} {work:?}"
            )
            .unwrap();
            assert_eq!(sample(None).since(all).unwrap(), work);
            assert_eq!(work.settlement.executions, 1);
            assert_eq!(work.settlement.probe_hits, expected);
            assert_eq!(
                session.pin().unwrap().output::<Count>(display).unwrap(),
                Some(expected)
            );
            assert!((1..=8).contains(&work.settlement.probe_candidates));
        }
    }
}

const FENCE: &str =
    include_str!("../../../../../proofs/lean/composition/indexed_disclosure/CombinedFence.lean");

/// The box of the model: the given float steps above ten, up to twelve.
fn above_ten(steps: u64) -> SpatialBox<3> {
    let low = f64::from_bits(10_f64.to_bits() + steps);
    SpatialBox::new([low; 3], [12.; 3]).unwrap()
}

/// Whether the grid alone would offer the room to the probe of 0..=10.
fn offered(area: SpatialBox<3>) -> bool {
    let cover = |b: SpatialBox<3>| Aabb::quantize(b.min(), b.max()).unwrap();
    cover(area).intersects(&cover(cube(0.)))
}

/// One room moves after a transaction probed and before it publishes. The
/// model says whether the grid's answer shows it and whether the fence holds.
/// Every room of an unchanged owner's lane is in the whole index, so this
/// probe answers those moves too; `worth-relational` asks each lane.
#[test]
fn a_box_crossing_the_exact_edge_inside_one_bin_retries_the_waiting_commit() {
    let start = FENCE.find("def fenceVector ").unwrap();
    let moves = &FENCE[start..];
    let moves = &moves[..moves.find("\n]").unwrap()];
    let moves: Vec<_> = moves.split('⟨').skip(1).collect();
    assert_eq!(moves.len(), 10);
    let mut replayed = 0;
    for case in moves {
        let [lane, owner, steps, new_owner, new_steps, before, after]: [u64; 7] =
            numbers(case.split('⟩').next().unwrap()).try_into().unwrap();
        if lane != 0 && (lane != owner || lane != new_owner) {
            continue;
        }
        replayed += 1;
        let mut flags = case.split(", ").filter_map(|f| f.parse::<bool>().ok());
        let [same_ids, held] = [flags.next().unwrap(), flags.next().unwrap()];
        let home = open(&RamDisk::new(), Calls::default());
        let author = principal(&home, "editor", EDITOR);
        let session = home.session(author).unwrap();
        let (buildings, room) = edit(&session, |d| {
            let one = d.insert(Building { address: 1 })?;
            let buildings = [one, d.insert(Building { address: 2 })?];
            let building = buildings[usize::try_from(owner - 1).unwrap()];
            let area = above_ten(steps);
            let floor = 1;
            Ok((
                buildings,
                d.insert(Room {
                    building,
                    floor,
                    area,
                })?,
            ))
        });
        if owner == new_owner {
            let ids = [steps, new_steps].map(|s| offered(above_ten(s)).then_some(room));
            assert_eq!(ids[0] == ids[1], same_ids, "{case}");
        }
        let mut answers = Vec::new();
        let (_, commit) = session
            .act(Run::fresh(author, Edit {}), |d, _| {
                d.edit_ordered(
                    &[()],
                    |v, ()| Ok::<_, Error>(v.probe::<Rooms>(&probe(1))?.len() as u64),
                    |_, count| {
                        answers.push(count);
                        Ok(())
                    },
                )?;
                if answers.len() == 1 {
                    edit(&home.session(author)?, |other| {
                        let area = above_ten(new_steps);
                        if owner == new_owner {
                            return other.set(room, Room::AREA, area);
                        }
                        other.delete(room)?;
                        let building = buildings[usize::try_from(new_owner - 1).unwrap()];
                        let floor = 1;
                        other
                            .insert(Room {
                                building,
                                floor,
                                area,
                            })
                            .map(drop)
                    });
                }
                d.insert(Building { address: 3 }).map(drop)
            })
            .and_then(Acted::executed)
            .unwrap();
        // A changed owner is a new room here, which the whole index notices.
        if held && owner == new_owner {
            assert_eq!(answers, [before], "{case}");
        } else {
            assert_eq!(answers, [before, after], "{case}");
        }
        assert_eq!(usize::from(commit.attempts()), answers.len());
    }
    assert_eq!(replayed, 8);
}
