//! Exercise the public operator selection across a hit and a bin-only miss.
use super::*;
use std::io::Write;
use worth_query_host::SnapshotRead;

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
        let display = edit(
            &session,
            vec![MapOp::SeedOwnedGrid {
                start: worth_query_decl::CanonicalF64::from_f64(start).unwrap(),
                step: worth_query_decl::CanonicalF64::from_f64(step).unwrap(),
                width: worth_query_decl::CanonicalF64::from_f64(width).unwrap(),
                query,
            }],
        )
        .displays[0];
        let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
        let sample = |subject| diagnostics.settlement_stats::<Count>(subject).unwrap();
        let subject = Some(display.id());
        for (floor, expected) in [(1, 1), (2, 0)] {
            let before = sample(subject);
            let all = sample(None);
            edit(&session, vec![MapOp::SetDisplayFloor { display, floor }]);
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
        let hooks = MapHooks::default();
        let home = open_with_hooks(&RamDisk::new(), Calls::default(), hooks.clone());
        let author = principal(&home, "editor", EDITOR);
        let session = home.session(author).unwrap();
        let seeded = edit(
            &session,
            vec![
                MapOp::InsertBuilding { address: 1 },
                MapOp::InsertBuilding { address: 2 },
            ],
        );
        let buildings = [seeded.buildings[0], seeded.buildings[1]];
        let building = buildings[usize::try_from(owner - 1).unwrap()];
        let room = edit(
            &session,
            vec![MapOp::InsertRoom {
                building,
                floor: 1,
                area: above_ten(steps),
            }],
        )
        .rooms[0];
        if owner == new_owner {
            let ids = [steps, new_steps].map(|s| offered(above_ten(s)).then_some(room));
            assert_eq!(ids[0] == ids[1], same_ids, "{case}");
        }
        let answers = Arc::new(Mutex::new(Vec::new()));
        {
            let answers = answers.clone();
            let home = home.clone();
            *hooks.on_probe.lock().unwrap() = Some(Box::new(move |count| {
                let mut log = answers.lock().unwrap();
                log.push(count as u64);
                if log.len() == 1 {
                    let area = above_ten(new_steps);
                    let other = home.session(author)?;
                    if owner == new_owner {
                        edit(&other, vec![MapOp::SetRoomArea { room, area }]);
                    } else {
                        let building = buildings[usize::try_from(new_owner - 1).unwrap()];
                        edit(
                            &other,
                            vec![
                                MapOp::DeleteRoom { room },
                                MapOp::InsertRoom {
                                    building,
                                    floor: 1,
                                    area,
                                },
                            ],
                        );
                    }
                }
                Ok(())
            }));
        }
        let (_, commit) = session
            .observe_publication(|session| {
                session.act_ephemeral(Edit {
                    ops: worth_query_decl::BoundedVec::new(vec![MapOp::ProbeRoomsAndHook {
                        floor: 1,
                    }])
                    .unwrap(),
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        *hooks.on_probe.lock().unwrap() = None;
        let answers = answers.lock().unwrap().clone();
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
