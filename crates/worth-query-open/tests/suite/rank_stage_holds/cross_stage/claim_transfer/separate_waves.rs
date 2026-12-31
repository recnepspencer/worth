use super::super::ranked_targets::{Edit, Member};
use super::*;

#[derive(WorthProducer)]
#[worth(name="assembly.mount", subject = Member, output=u64, emits(Stud), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, POSITION}))]
pub struct Mount;

/// An authored tie to a derived stud. It outlives edits only with it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "assembly.stay", from = Frame, to = Stud, on_delete = detach)]
pub struct Stay;

#[derive(WorthAction)]
#[worth(name = "assembly.brace", writes(Stay))]
pub struct Brace {}

worth_program! {
    pub struct Mounting;
    name:"assembly.mounting",
    entities:[Frame,Member,Stud],
    relations:[Stay],
    actions:[Edit,Brace],
    producers:[Mount],
    queries:[Studs],
    naming:[AssemblyNames],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

mod lineage;

/// A parent's key lives again beside the rows an earlier life supplied.
mod reborn_parents;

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
    let home =
        worth_query_open::HomeBuilder::<Mounting>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Mount>(move |r, id, rows| {
                let rank = r.read_field(id, Member::POSITION)?;
                let step = r.read_field(id, Member::BIAS)?;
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
        .act(Run::fresh(who, Edit {}), |d, _| {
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
        .act(Run::fresh(who, Edit {}), |d, _| {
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
