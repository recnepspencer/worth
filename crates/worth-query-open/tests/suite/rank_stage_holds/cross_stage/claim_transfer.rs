//! A current layout can still relinquish its stud when an earlier raise
//! publishes into its empty probe. Neither rank 1 input is edited.
use super::quint_traces::Observation;
use super::*;
use worth_query_decl::EntityId;
use worth_query_host::{Session, SnapshotRead};
use worth_relational::ProducerDefect;

#[derive(WorthEntity)]
#[worth(name="assembly.stud",disclosed_with=Frame,via=frame,emitted_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthQuery)]
#[worth(name="assembly.studs",from=Stud,public,order_by(position))]
pub struct Studs;

#[derive(WorthProducer)]
#[worth(name="assembly.layout", subject = Member, output=u64, names(AssemblyNames), emits(Stud,Bears), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{AFTER, BIAS, FRAME, HOST, PLAN, POSITION}, Stud::FRAME), reads_earlier(Peg::LENGTH), probes_earlier(Lengths))]
pub struct Layout;

/// The studs a member's layout currently emits.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "assembly.bears", from = Member, to = Stud)]
pub struct Bears;

#[derive(WorthProducer)]
#[worth(name="assembly.raise", subject = Member, output=u64, emits(Peg), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, PEGS, POSITION}, Stud::POSITION, Peg::FRAME))]
pub struct Raise;

/// An authored tie to a derived peg. It outlives edits only with the peg.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "assembly.tether", from = Frame, to = Peg, on_delete = detach)]
pub struct Tether;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "assembly.claim_edit_op")]
#[repr(u8)]
pub enum ClaimEditOp {
    SeedMembers {
        count: u64,
        bias: u64,
    } = 1,
    SetBias {
        members: Vec<EntityRef<Member>>,
        bias: u64,
    } = 2,
    SetPegs {
        member: EntityRef<Member>,
        pegs: BoundedString<64>,
    } = 3,
    RelateTether {
        frame: EntityRef<Frame>,
        peg: EntityRef<Peg>,
    } = 4,
}

#[derive(Debug, Default)]
pub struct ClaimEditOut {
    pub frame: Option<EntityRef<Frame>>,
    pub members: Vec<EntityRef<Member>>,
}

#[worth_query_host::action(name = "assembly.edit", writes(Frame, Member, Tether))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Assembly, Edit>,
    op: ClaimEditOp,
) -> Result<ClaimEditOut, worth_query_host::Error> {
    let mut out = ClaimEditOut::default();
    match op {
        ClaimEditOp::SeedMembers { count, bias } => {
            let frame = d.insert(Frame { revision: 0 })?;
            out.frame = Some(frame);
            for position in 0..count {
                out.members.push(d.insert(Member {
                    frame,
                    position,
                    plan: text(""),
                    pegs: text(""),
                    host: None,
                    after: None,
                    bias,
                })?);
            }
        }
        ClaimEditOp::SetBias { members, bias } => {
            for member in members {
                d.set(member, Member::BIAS, bias)?;
            }
        }
        ClaimEditOp::SetPegs { member, pegs } => d.set(member, Member::PEGS, pegs)?,
        ClaimEditOp::RelateTether { frame, peg } => d.relate::<Tether>(frame, peg)?,
    }
    Ok(out)
}

#[derive(WorthNamingScheme)]
#[worth(name="assembly.stud_names", entity=Stud, role=Role, split(Side=Side))]
pub struct AssemblyNames;

worth_program! {
    pub struct Assembly;
    name:"assembly.frame",




    declare: [Lengths, Frame,Member,Stud,Peg, Layout,Raise, Edit, AssemblyNames, Studs,Pegs, Tether,Bears],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

const SIDES: &str = "k:1<q#1 n:2<q#2";

/// Every order of an origin, an arrival and another sibling.
const RANKS: [[u64; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let position = r.read_field(id, Member::POSITION)?;
                let claims = if position == 0 {
                    r.read_field(id, Member::BIAS)? != 3
                } else {
                    let frame = r.read_field(id, Member::FRAME)?;
                    !has_peg(r, frame, 4)?
                };
                layouts.lock().unwrap().push(("layout", position));
                if claims {
                    rows.put(PlanKey::word("s"), NewStud { position })?;
                }
                Ok(position)
            })
            .bind_row_producer::<Raise>(move |r, id, rows| {
                if r.read_field(id, Member::POSITION)? == 0 {
                    let length = r.read_field(id, Member::BIAS)?;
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
    let first = s
        .act(Run::fresh(Edit {
            op: ClaimEditOp::SeedMembers { count: 2, bias: 3 },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .members[0];
    let standing = || {
        let pin = s.pin().unwrap();
        let studs = pin.query(Studs).unwrap();
        let pegs = pin.query(Pegs).unwrap();
        assert_eq!((studs.rows().len(), pegs.rows().len()), (1, 1));
        (
            pin.get_row(studs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .position,
            pin.get_row(pegs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .length,
        )
    };
    assert_eq!(standing(), (1, 3));
    let head = s.pin().unwrap().commit();
    trace.lock().unwrap().clear();
    let result = s
        .act(Run::fresh(Edit {
            op: ClaimEditOp::SetBias {
                members: vec![first],
                bias: length,
            },
        }))
        .and_then(Acted::executed);
    // Discovery can repeat a callback. Check the stage transitions,
    // including the raise before a real refusal.
    let mut events = trace.lock().unwrap();
    events.dedup();
    let contested = matches!(result, Err(ref e) if e.code() == "REL_CONTESTED_KEY");
    if length == 4 {
        result.unwrap();
        assert_eq!(standing(), (0, 4));
        assert_eq!(*events, [("layout", 0), ("raise", 4), ("layout", 1)]);
    } else {
        assert!(
            matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(inner)) if matches!(inner.as_ref(), worth_relational::Error::ContestedKey{row:"assembly.stud",subject} if *subject == first.id()))
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(standing(), (1, 3));
        assert_eq!(*events, [("layout", 0), ("raise", 5)]);
    }
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    let stud = pin.get_row(studs.rows()[0].id().unwrap()).unwrap().unwrap();
    Observation {
        callbacks: events.iter().map(|&(name, _)| name).collect(),
        contested,
        changed: pin.commit() != head,
        holders: studs.rows().len(),
        position: stud.position,
        notes: 0,
        bookmarks: 0,
        bound: stud.frame == pin.get_row(first).unwrap().unwrap().frame,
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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let rank = r.read_field(id, Member::POSITION)?;
                let step = r.read_field(id, Member::BIAS)?;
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
                                NamePlan::split::<AssemblyNames, _>(
                                    parent,
                                    Role::Side,
                                    Side { index },
                                ),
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
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let members = s
        .act(Run::fresh(Edit {
            op: ClaimEditOp::SeedMembers { count: 2, bias: 0 },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .members;
    let before = s.pin().unwrap();
    let parent = before.query(Studs).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(parent.id()).unwrap().unwrap();
    s.act(Run::fresh(Edit {
        op: ClaimEditOp::SetBias { members, bias: 1 },
    }))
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
mod separate_waves;

/// One frame's members at the given ranks, all at step 0.
fn crew<const N: usize>(
    s: &Session<Assembly>,
    _who: EntityId,
) -> (EntityRef<Frame>, [EntityRef<Member>; N]) {
    let seeded = s
        .act(Run::fresh(Edit {
            op: ClaimEditOp::SeedMembers {
                count: N as u64,
                bias: 0,
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    (seeded.frame.unwrap(), seeded.members.try_into().unwrap())
}

fn advance(s: &Session<Assembly>, _who: EntityId, members: &[EntityRef<Member>], step: u64) {
    s.act(Run::fresh(Edit {
        op: ClaimEditOp::SetBias {
            members: members.to_vec(),
            bias: step,
        },
    }))
    .and_then(Acted::executed)
    .unwrap();
}

/// The stud at each position, with its name.
fn standing(s: &Session<Assembly>) -> BTreeMap<u64, (EntityRef<Stud>, EntityName)> {
    let pin = s.pin().unwrap();
    let rows = pin.query(Studs).unwrap();
    let studs = rows.rows().iter().map(|row| {
        let id = row.id().unwrap();
        let name = pin.name_of(id.id()).unwrap().unwrap();
        (pin.row(id).unwrap().position, (id, name))
    });
    studs.collect()
}

mod replacements;
mod returning_parents;

mod pending_sets;
mod recursive_exchange;
