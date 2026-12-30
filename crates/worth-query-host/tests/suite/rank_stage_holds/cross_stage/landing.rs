//! Main has no stud at rank two. A merge brings both the unnamed stud
//! and its authored link, then two earlier raises trade the matching peg.
use super::*;
use worth_query_host::{Session, MAIN};

#[test]
fn a_merged_unnamed_stud_keeps_its_note_across_a_probe_miss() {
    merge(false);
}

#[test]
fn a_merged_unnamed_stud_keeps_its_blocking_link_across_a_probe_miss() {
    merge(true);
}

// The first raise follows t. Its peg moves away from length 3, changing
// u and waking the second raise, whose peg moves back to length 3.
fn rig(
    studs: Arc<OnceLock<[EntityRef<Stud>; 2]>>,
    attempts: Arc<Mutex<Vec<bool>>>,
) -> Home<Authored> {
    Home::<Authored>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout, Member>(move |r, id, rows| {
            let frame = r.field(id, Member::FRAME)?;
            let rank = r.field(id, Member::POSITION)?;
            let plan = r.field(id, Member::PLAN)?;
            let plan = match rank {
                0 => plan.as_str(),
                1 => {
                    if has_peg(r, frame, 3)? {
                        "u:2"
                    } else {
                        "u:5"
                    }
                }
                _ => {
                    let keep = has_peg(r, frame, 3)?;
                    attempts.lock().unwrap().push(keep);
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
        .produce_rows::<Raise, Member>(move |r, id, rows| {
            let rank = r.field(id, Member::POSITION)?;
            let watch = !r.field(id, Member::PEGS)?.as_str().is_empty();
            let plan = match rank {
                0 if watch && r.field(studs.get().unwrap()[0], Stud::LENGTH)? == 2 => "n:6",
                0 => "n:3",
                1 if watch && r.field(studs.get().unwrap()[1], Stud::LENGTH)? == 5 => "p:3",
                1 => "p:4",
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
    seen: Arc<Mutex<Vec<bool>>>,
}

fn setup() -> Landing {
    let triggers = Arc::new(OnceLock::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let home = rig(triggers.clone(), seen.clone());
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let ((frame, first, second, last), _) = s
        .act::<Annotate, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position, plan| Member {
                frame,
                position,
                plan: text(plan),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            };
            Ok((
                frame,
                d.insert(member(0, "t:1"))?,
                d.insert(member(1, ""))?,
                d.insert(member(2, ""))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let base = s.pin().unwrap().query(Studs).unwrap();
    triggers
        .set([base.rows()[0].id().unwrap(), base.rows()[1].id().unwrap()])
        .unwrap();
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PEGS, text("watch"))?;
        d.set(second, Member::PEGS, text("watch"))
    })
    .and_then(Acted::executed)
    .unwrap();

    Landing {
        s,
        frame,
        first,
        last,
        seen,
    }
}

fn merge(block: bool) {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup();
    let who = s.principal();
    let branches = s.branches();
    let draft = branches.create("annotated").unwrap();
    branches.switch(draft).unwrap();
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PLAN, text("t:2"))?;
        d.set(last, Member::PLAN, text("s:3"))
    })
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let linked = pin.query(Studs).unwrap().rows()[1].id().unwrap();
    assert_eq!(pin.name_of(linked.id()).unwrap(), None);
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        if block {
            d.relate::<Anchor>(frame, linked)
        } else {
            d.relate::<Note>(frame, linked)
        }
    })
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(MAIN).unwrap();
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| d.set(frame, Frame::REVISION, 1))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);
    seen.lock().unwrap().clear();
    let merged = branches.merge_branch(draft, None, None);
    let mut probes = seen.lock().unwrap().clone();
    probes.dedup();
    assert_eq!(probes, [true, false, true], "{merged:?}");
    merged.unwrap();
    let pin = s.pin().unwrap();
    let restored = pin.query(Studs).unwrap().rows()[1].id().unwrap();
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
    } = setup();
    let edit = |plan: &str| {
        s.act::<Annotate, _>(Run::Fresh, s.principal(), None, |d| {
            d.set(last, Member::PLAN, text(plan))
        })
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
    s.act::<Annotate, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(first, Member::PLAN, text("t:2"))?;
        d.set(
            last,
            Member::PLAN,
            text("a:7<w#1 b:8<w#2 z:9=z0|a:7 b:8 z:9"),
        )
    })
    .and_then(Acted::executed)
    .unwrap();
    let mut probes = seen.lock().unwrap().clone();
    probes.dedup();
    assert_eq!(probes, [true, false, true]);
    let current = ids();
    assert_eq!(current.len(), 3);
    for id in current {
        assert!(!retired.contains(&id));
        assert_eq!(s.pin().unwrap().name_of(id.id()).unwrap(), None);
    }
}
