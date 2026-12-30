//! A current layout can still relinquish its stud when an earlier raise
//! publishes into its empty probe. Neither rank 1 input is edited.
use super::quint_traces::Observation;
use super::*;
use worth_query_host::Error;

#[derive(WorthSchema)]
#[worth(entity="assembly.stud",disclosed_with=Frame,via=frame,emitted_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthQuery)]
#[worth(query="assembly.studs",from=Stud,public,order_by(position))]
pub struct Studs;

#[derive(WorthProducer)]
#[worth(producer="assembly.layout",evaluation=fresh,output=u64,reads(Member,Stud),
    reads_earlier(Peg),required,emits(Stud),rank=Member::POSITION,owner=Member::FRAME)]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(producer="assembly.raise",evaluation=fresh,output=u64,reads(Member,Stud,Peg),
    required,emits(Peg),rank=Member::POSITION,owner=Member::FRAME)]
pub struct Raise;

#[derive(WorthAction)]
#[worth(action = "assembly.edit", writes(Frame, Member))]
pub struct Edit {}

#[derive(WorthNamingScheme)]
#[worth(scheme="assembly.stud_names", entity=Stud, role=Role, split(Side=Side))]
pub struct AssemblyNames;

worth_program! {
    pub struct Assembly;
    name:"assembly.frame",
    entities:[Frame,Member,Stud,Peg],
    indexes:[Lengths],
    actions:[Edit],
    producers:[Layout,Raise],
    queries:[Studs,Pegs],
    naming:[AssemblyNames],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_earlier_raise_can_wake_the_later_holder_to_release_its_key() {
    move_peg(4);
}

#[test]
fn a_contest_is_final_only_after_the_earlier_raise_misses_the_probe() {
    move_peg(5);
}

pub(super) fn move_peg(length: u64) -> Observation {
    let trace = Arc::new(Mutex::new(Vec::new()));
    let layouts = trace.clone();
    let raises = trace.clone();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout, Member>(move |r, id, rows| {
            let position = r.field(id, Member::POSITION)?;
            let claims = if position == 0 {
                r.field(id, Member::BIAS)? != 3
            } else {
                let frame = r.field(id, Member::FRAME)?;
                !has_peg(r, frame, 4)?
            };
            layouts.lock().unwrap().push(("layout", position));
            if claims {
                rows.put(PlanKey::word("s"), NewStud { position })?;
            }
            Ok(position)
        })
        .produce_rows::<Raise, Member>(move |r, id, rows| {
            if r.field(id, Member::POSITION)? == 0 {
                let length = r.field(id, Member::BIAS)?;
                raises.lock().unwrap().push(("raise", length));
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (first, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position| Member {
                frame,
                position,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 3,
            };
            let first = d.insert(member(0))?;
            d.insert(member(1))?;
            Ok(first)
        })
        .and_then(Acted::executed)
        .unwrap();
    let standing = || {
        let pin = s.pin().unwrap();
        let studs = pin.query(Studs).unwrap();
        let pegs = pin.query(Pegs).unwrap();
        assert_eq!((studs.rows().len(), pegs.rows().len()), (1, 1));
        (
            pin.get(studs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .position,
            pin.get(pegs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .length,
        )
    };
    assert_eq!(standing(), (1, 3));
    let head = s.pin().unwrap().commit();
    trace.lock().unwrap().clear();
    let result = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(first, Member::BIAS, length)
        })
        .and_then(Acted::executed);
    // Discovery can repeat a callback. Check the stage transitions,
    // including the raise before a real refusal.
    let mut events = trace.lock().unwrap();
    events.dedup();
    let contested = matches!(result, Err(Error::ContestedKey { .. }));
    if length == 4 {
        result.unwrap();
        assert_eq!(standing(), (0, 4));
        assert_eq!(*events, [("layout", 0), ("raise", 4), ("layout", 1)]);
    } else {
        assert!(
            matches!(result,Err(Error::ContestedKey{row:"assembly.stud",subject}) if subject == first.id())
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(standing(), (1, 3));
        assert_eq!(*events, [("layout", 0), ("raise", 5)]);
    }
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    let stud = pin.get(studs.rows()[0].id().unwrap()).unwrap().unwrap();
    Observation {
        callbacks: events.iter().map(|&(name, _)| name).collect(),
        contested,
        changed: pin.commit() != head,
        holders: studs.rows().len(),
        position: stud.position,
        notes: 0,
        bookmarks: 0,
        bound: stud.frame == pin.get(first).unwrap().unwrap().frame,
    }
}

#[test]
fn a_later_rank_can_refill_an_earlier_ranks_split_parent() {
    ranked_refill(false);
}

#[test]
fn a_later_rank_can_refill_the_old_key_of_a_moved_birth() {
    ranked_refill(true);
}

fn ranked_refill(move_birth: bool) {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout, Member>(move |r, id, rows| {
            let rank = r.field(id, Member::POSITION)?;
            let step = r.field(id, Member::BIAS)?;
            let parent = PlanKey::word("parent");
            match (rank, step) {
                (0, 0) => {
                    let row = rows.put(parent, NewStud { position: 0 })?;
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&parent))?;
                }
                (0, 1) if move_birth => {
                    let row = rows.put(PlanKey::word("moved"), NewStud { position: 1 })?;
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&parent))?;
                }
                (0, 1) => {
                    for (index, key) in [(1, "left"), (2, "right")] {
                        let row = rows.put(PlanKey::word(key), NewStud { position: index })?;
                        rows.name(
                            row,
                            NamePlan::split::<AssemblyNames, _>(parent, Role::Side, Side { index }),
                        )?;
                    }
                }
                (1, 1) => {
                    rows.put(parent, NewStud { position: 0 })?;
                }
                _ => {}
            }
            Ok(step)
        })
        .produce_rows::<Raise, Member>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (members, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position| Member {
                frame,
                position,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            };
            Ok([d.insert(member(0))?, d.insert(member(1))?])
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let parent = before.query(Studs).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(parent.id()).unwrap().unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        for member in members {
            d.set(member, Member::BIAS, 1)?;
        }
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    let studs = after.query(Studs).unwrap();
    assert_eq!(studs.rows().len(), if move_birth { 2 } else { 3 });
    for (i, row) in studs.rows().iter().enumerate() {
        let id = row.id().unwrap();
        assert_ne!(id, parent);
        let held = after.name_of(id.id()).unwrap();
        assert_eq!(held.is_some(), i != 0);
        if move_birth && i == 1 {
            assert_eq!(held, Some(name));
        }
    }
}

// The producer reads only its subject. The shared footprint serializes
// the two ranks, so the first name plan must outlive its publication wave.
mod separate_waves {
    use super::super::ranked_targets::{Edit, Member};
    use super::*;

    #[derive(WorthProducer)]
    #[worth(producer="assembly.mount",evaluation=fresh,output=u64,reads(Member),
        required,emits(Stud),rank=Member::POSITION,owner=Member::FRAME)]
    pub struct Mount;

    worth_program! {
        pub struct Mounting;
        name:"assembly.mounting",
        entities:[Frame,Member,Stud],
        actions:[Edit],
        producers:[Mount],
        queries:[Studs],
        naming:[AssemblyNames],
        authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Refill {
        Move,
        Renew,
        Replace,
        Continue,
        Duplicate,
        Unnamed,
    }

    #[test]
    fn an_authored_birth_moves_across_ranked_waves_without_losing_its_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Move);
        }
    }

    #[test]
    fn a_renewable_birth_moves_across_ranked_waves_without_losing_its_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Renew);
        }
    }

    #[test]
    fn a_different_birth_at_the_same_key_gets_a_fresh_holder() {
        for holder in [0, 1] {
            refill(holder, Refill::Replace);
        }
    }

    #[test]
    fn an_unnamed_refill_cannot_inherit_a_live_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Unnamed);
        }
    }

    #[test]
    fn continuing_the_same_birth_keeps_the_holder_across_ranks() {
        for holder in [0, 1] {
            refill(holder, Refill::Continue);
        }
    }

    #[test]
    fn two_keys_cannot_claim_the_same_birth_across_ranks() {
        for holder in [0, 1] {
            refill(holder, Refill::Duplicate);
        }
    }

    // The middle rank asks to retire the holder in place. The earlier
    // move already needs that name, even though the last rank has not
    // released the old key yet.
    #[test]
    fn an_earlier_move_reserves_the_live_lender_until_its_rank_runs() {
        refill(2, Refill::Move);
    }

    #[test]
    fn an_earlier_renewal_reserves_the_live_lender_until_its_rank_runs() {
        refill(2, Refill::Renew);
    }

    fn refill(holder: u64, change: Refill) {
        let moves = matches!(change, Refill::Move | Refill::Renew | Refill::Duplicate);
        let home = Home::<Mounting>::builder(RamMedia::new(&RamDisk::new()), config())
            .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
            .produce_rows::<Mount, Member>(move |r, id, rows| {
                let rank = r.field(id, Member::POSITION)?;
                let step = r.field(id, Member::BIAS)?;
                let mover = if holder == 2 { 0 } else { holder };
                if (rank == holder && step == 0) || (rank == mover && step == 1 && moves) {
                    let position = step + 1;
                    let row = rows.put(PlanKey::number(position), NewStud { position })?;
                    let occurrence = PlanKey::word("mount");
                    let plan = if change == Refill::Renew {
                        NamePlan::renewable_birth::<AssemblyNames>(&occurrence)
                    } else {
                        NamePlan::birth::<AssemblyNames>(&occurrence)
                    };
                    rows.name(row, plan)?;
                } else if rank != holder && step == 1 {
                    let row = rows.put(PlanKey::number(1), NewStud { position: 1 })?;
                    if holder == 2 {
                        rows.name(row, NamePlan::retire())?;
                        return Ok(step);
                    }
                    let birth = match change {
                        Refill::Replace => "other",
                        Refill::Continue | Refill::Duplicate => "mount",
                        Refill::Move | Refill::Renew | Refill::Unnamed => return Ok(step),
                    };
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&PlanKey::word(birth)))?;
                }
                Ok(step)
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "rigger", OWNER);
        let s = home.session(who).unwrap();
        let (members, _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let frame = d.insert(Frame { revision: 0 })?;
                let member = |position| Member {
                    frame,
                    position,
                    bias: 0,
                };
                let mut members = vec![d.insert(member(0))?, d.insert(member(1))?];
                if holder == 2 {
                    members.push(d.insert(member(2))?);
                }
                Ok(members)
            })
            .and_then(Acted::executed)
            .unwrap();
        let before = s.pin().unwrap();
        let old = before.query(Studs).unwrap().rows()[0].id().unwrap();
        let name = before.name_of(old.id()).unwrap().unwrap();
        let result = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                for &member in &members {
                    d.set(member, Member::BIAS, 1)?;
                }
                Ok(())
            })
            .and_then(Acted::executed);
        let after = s.pin().unwrap();
        if change == Refill::Duplicate {
            assert_eq!(result.unwrap_err().spec().code, "REL_DUPLICATE_BIRTH");
            assert_eq!(after.commit(), before.commit());
            return;
        }
        result.unwrap();
        let studs = after.query(Studs).unwrap();
        assert_eq!(studs.rows().len(), if moves { 2 } else { 1 });
        let arrival = studs.rows()[0].id().unwrap();
        let current = after.name_of(arrival.id()).unwrap();
        if change == Refill::Continue {
            assert_eq!(arrival, old);
            assert_eq!(current, Some(name));
            return;
        }
        assert_ne!(arrival, old);
        assert_eq!(current.is_some(), change == Refill::Replace);
        assert_ne!(current, Some(name));
        if moves {
            let moved = studs.rows()[1].id().unwrap();
            assert_eq!(moved == old, change == Refill::Renew);
            assert_eq!(after.name_of(moved.id()).unwrap(), Some(name));
        } else {
            assert!(matches!(
                after.resolve_name(name, NameSelection::Exact).unwrap(),
                ResolvedName::Retired { .. }
            ));
        }
    }
}

#[test]
fn recursive_ranks_cannot_renew_before_the_pool_closes() {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout, Member>(|_, _, rows| {
            let key = PlanKey::number(1);
            let row = rows.put(key, NewStud { position: 1 })?;
            rows.name(row, NamePlan::renewable_birth::<AssemblyNames>(&key))?;
            Ok(0)
        })
        .produce_rows::<Raise, Member>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            d.insert(Member {
                frame,
                position: 0,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            })
        })
        .and_then(Acted::executed);
    assert!(matches!(result, Err(Error::ProducerRefused { reason })
        if reason.contains("disclosed terminal birth")));
    assert_eq!(s.pin().unwrap().commit(), before);
}
