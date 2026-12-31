//! Main lacks the last stud. A merge brings it and its authored link,
//! then earlier raises change which slot the last layout emits.
mod arrivals;
mod replay;
mod signed;
mod ties;

use super::*;
use worth_query_host::{Session, SnapshotRead, MAIN};

#[test]
fn a_merged_unnamed_stud_keeps_its_note_across_a_probe_miss() {
    merge(Route::Probe, false);
}

#[test]
fn a_merged_unnamed_stud_keeps_its_blocking_link_across_a_probe_miss() {
    merge(Route::Probe, true);
}

#[test]
fn a_rekeyed_merge_arrival_keeps_its_note_across_a_probe_miss() {
    merge(Route::Rekey, false);
}

#[test]
fn a_rekeyed_merge_arrival_keeps_its_blocking_link_across_a_probe_miss() {
    merge(Route::Rekey, true);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Probe,
    Rekey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Original,
    Moved,
    Empty,
}

// The first raise follows t. Its peg moves away from length 3, changing
// u and waking the second raise, whose peg moves back to length 3.
fn rig(
    route: Route,
    studs: Arc<OnceLock<Vec<EntityRef<Stud>>>>,
    attempts: Arc<Mutex<Vec<Step>>>,
) -> Home<Authored> {
    worth_query_open::HomeBuilder::<Authored>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_row_producer::<Layout>(move |r, id, rows| {
            let frame = r.read_field(id, Member::FRAME)?;
            let rank = r.read_field(id, Member::POSITION)?;
            let plan = r.read_field(id, Member::PLAN)?;
            let plan = match rank {
                // Each head can change one input and still emit the row
                // that the two changes together omit.
                0 => match plan.as_str().split_once('|') {
                    Some((_, after)) if r.read_field(id, Member::BIAS)? == 1 => after,
                    Some((before, _)) => before,
                    None => plan.as_str(),
                },
                1 => {
                    if has_peg(r, frame, 3)? {
                        "u:2"
                    } else {
                        "u:5"
                    }
                }
                // A fixed row lets a replay change both plans without
                // changing the emitted row in the selected commit.
                2 if r.read_field(id, Member::BIAS)? == 1 => "z:9=z0",
                2 if r.read_field(id, Member::BIAS)? == 2 => "z:9",
                2 if route == Route::Rekey => {
                    if has_peg(r, frame, 4)? {
                        "r:10"
                    } else {
                        "r:11"
                    }
                }
                3 if !plan.as_str().is_empty() => {
                    // The three raises move in order. Keep w's identity
                    // under v, omit it, then return to the source plan.
                    let step = if has_peg(r, frame, 3)? && !has_peg(r, frame, 6)? {
                        Step::Original
                    } else if has_peg(r, frame, 4)? {
                        Step::Moved
                    } else if has_peg(r, frame, 8)? {
                        Step::Empty
                    } else {
                        Step::Original
                    };
                    attempts.lock().unwrap().push(step);
                    match step {
                        Step::Original => plan.as_str(),
                        Step::Empty => return Ok(rank),
                        Step::Moved => {
                            let slot = rows.put(
                                PlanKey::word("v"),
                                NewStud {
                                    key: text("v"),
                                    length: 3,
                                },
                            )?;
                            rows.name(slot, NamePlan::merge_keeping(PlanKey::word("w"), &[]))?;
                            return Ok(rank);
                        }
                    }
                }
                _ => {
                    let keep = has_peg(r, frame, 3)?;
                    attempts
                        .lock()
                        .unwrap()
                        .push(if keep { Step::Original } else { Step::Empty });
                    if !keep {
                        return Ok(rank);
                    }
                    // A second plan can replace tentative restorations
                    // once the first raise has moved its peg.
                    match plan.as_str().split_once('|') {
                        Some((_, after)) if has_peg(r, frame, 6)? => after,
                        Some((before, _)) => before,
                        None => plan.as_str(),
                    }
                }
            };
            lay::<_, StudNames, _>(rows, plan, |key, length| NewStud {
                key: text(key),
                length,
            })?;
            Ok(rank)
        })
        .bind_row_producer::<Raise>(move |r, id, rows| {
            let rank = r.read_field(id, Member::POSITION)?;
            let watch = !r.read_field(id, Member::PEGS)?.as_str().is_empty();
            let plan = match rank {
                0 if watch && r.read_field(studs.get().unwrap()[0], Stud::LENGTH)? == 2 => "n:6",
                0 => "n:3",
                1 if watch && r.read_field(studs.get().unwrap()[1], Stud::LENGTH)? == 5 => "p:3",
                1 => "p:4",
                2 if watch && r.read_field(studs.get().unwrap()[2], Stud::LENGTH)? == 11 => "q:9",
                2 if route == Route::Rekey => "q:8",
                _ => "",
            };
            lay::<_, PegNames, _>(rows, plan, |key, length| NewPeg {
                key: text(key),
                length,
            })?;
            Ok(rank)
        })
        .open()
        .unwrap()
        .0
}

struct Landing {
    s: Session<Authored>,
    frame: EntityRef<Frame>,
    first: EntityRef<Member>,
    last: EntityRef<Member>,
    seen: Arc<Mutex<Vec<Step>>>,
}

fn setup(route: Route) -> Landing {
    setup_with_home(route).1
}

fn setup_with_home(route: Route) -> (Home<Authored>, Landing) {
    let triggers = Arc::new(OnceLock::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let home = rig(route, triggers.clone(), seen.clone());
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let mut plans = vec![(0, text("t:1")), (1, text("")), (2, text(""))];
    if route == Route::Rekey {
        plans.push((3, text("")));
    }
    let (out, _) = s
        .act(Run::fresh(Annotate::one(AnnotateOp::SeedFrameMembers {
            plans,
        })))
        .and_then(Acted::executed)
        .unwrap();
    let frame = out.frames[0];
    let first = out.members[0];
    let second = out.members[1];
    let third = out.members[2];
    let last = if route == Route::Rekey {
        out.members[3]
    } else {
        third
    };
    let base = s.pin().unwrap().query(Studs).unwrap();
    triggers
        .set(base.rows().iter().map(|row| row.id().unwrap()).collect())
        .unwrap();
    let mut ops = vec![AnnotateOp::SetPegs {
        member: first,
        pegs: text("watch"),
    }];
    if route == Route::Rekey {
        ops.push(AnnotateOp::SetPegs {
            member: third,
            pegs: text("watch"),
        });
    }
    ops.push(AnnotateOp::SetPegs {
        member: second,
        pegs: text("watch"),
    });
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();

    (
        home,
        Landing {
            s,
            frame,
            first,
            last,
            seen,
        },
    )
}

fn merge(route: Route, block: bool) {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(route);
    let _who = s.principal();
    let branches = s.branches();
    let draft = branches.create("annotated").unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(vec![
            AnnotateOp::SetPlan {
                member: first,
                plan: text("t:2"),
            },
            AnnotateOp::SetPlan {
                member: last,
                plan: text(if route == Route::Rekey {
                    "w:3=w0"
                } else {
                    "s:3"
                }),
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let linked = pin.query(Studs).unwrap().rows()[1].id().unwrap();
    let name = pin.name_of(linked.id()).unwrap();
    assert_eq!(name.is_some(), route == Route::Rekey);
    s.act(Run::fresh(Annotate::one(if block {
        AnnotateOp::RelateAnchor {
            frame,
            stud: linked,
        }
    } else {
        AnnotateOp::RelateNote {
            frame,
            stud: linked,
        }
    })))
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(MAIN).unwrap();
    s.act(Run::fresh(Annotate::one(AnnotateOp::SetFrameRevision {
        frame,
        revision: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(
        s.pin().unwrap().query(Studs).unwrap().rows().len(),
        2 + usize::from(route == Route::Rekey)
    );
    seen.lock().unwrap().clear();
    let merged = branches.merge_branch(draft, None, None);
    let mut probes = seen.lock().unwrap().clone();
    probes.dedup();
    let expected: &[Step] = match route {
        Route::Probe => &[Step::Original, Step::Empty, Step::Original],
        Route::Rekey => &[Step::Original, Step::Moved, Step::Empty, Step::Original],
    };
    assert_eq!(probes, expected, "{merged:?}");
    merged.unwrap();
    let pin = s.pin().unwrap();
    let restored = pin.query(Studs).unwrap().rows()[1].id().unwrap();
    assert_eq!(pin.name_of(restored.id()).unwrap(), name);
    let links = if block {
        pin.neighbors::<Anchor>(frame, 2).unwrap()
    } else {
        pin.neighbors::<Note>(frame, 2).unwrap()
    };
    let targets = links
        .rows()
        .map(|row| row.id().unwrap())
        .collect::<Vec<_>>();
    assert_eq!((restored, targets), (linked, vec![linked]));
}

#[test]
fn unnamed_rows_cannot_take_the_ids_of_withdrawn_birth_and_split_reservations() {
    let Landing {
        s,
        first,
        last,
        seen,
        ..
    } = setup(Route::Probe);
    let edit = |plan: &str| {
        s.act(Run::fresh(Annotate::one(AnnotateOp::SetPlan {
            member: last,
            plan: text(plan),
        })))
        .and_then(Acted::executed)
        .unwrap();
    };
    edit("w:7=w0");
    edit("a:7<w#1 b:8<w#2 z:9=z0");
    let ids = || {
        s.pin()
            .unwrap()
            .query(Studs)
            .unwrap()
            .rows()
            .iter()
            .skip(2)
            .map(|row| row.id().unwrap())
            .collect::<Vec<_>>()
    };
    let retired = ids();
    assert_eq!(retired.len(), 3);
    edit("");
    seen.lock().unwrap().clear();
    // Reclaim all three retired IDs on the first hit. The miss withdraws
    // the whole set. On the final hit the same keys have no name plans.
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(vec![
            AnnotateOp::SetPlan {
                member: first,
                plan: text("t:2"),
            },
            AnnotateOp::SetPlan {
                member: last,
                plan: text("a:7<w#1 b:8<w#2 z:9=z0|a:7 b:8 z:9"),
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let mut probes = seen.lock().unwrap().clone();
    probes.dedup();
    assert_eq!(probes, [Step::Original, Step::Empty, Step::Original]);
    let current = ids();
    assert_eq!(current.len(), 3);
    for id in current {
        assert!(!retired.contains(&id));
        assert_eq!(s.pin().unwrap().name_of(id.id()).unwrap(), None);
    }
}
