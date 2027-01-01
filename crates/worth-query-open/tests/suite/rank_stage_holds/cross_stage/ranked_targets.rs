//! A standing ranked key can change hands after a same-rank prerequisite.
//! Frozen rows that refer to it can themselves have authored links.
use super::claim_transfer::{NewStud, Stud, Studs};
use super::quint_traces::Observation;
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name="assembly.member",disclosed_with=Frame,via=frame)]
pub struct Member {
    pub frame: EntityRef<Frame>,
    pub position: u64,
    pub bias: u64,
}

#[derive(WorthProducer)]
#[worth(name="assembly.scout", subject = Member, output=u64, emits(Tag), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, FRAME, POSITION}, Tag::FRAME), reads_earlier(Stud::FRAME))]
pub struct Scout;

#[derive(WorthProducer)]
#[worth(name="assembly.scouted_layout", subject = Member, output=u64, uses(Scout), emits(Stud), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, FRAME, POSITION}, Tag::FRAME, Stud::FRAME), probes(Sizes))]
pub struct ScoutedLayout;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "assembly.target_edit_op")]
#[repr(u8)]
pub enum TargetEditOp {
    SeedMembers {
        count: u64,
    } = 1,
    SetBiases {
        members: Vec<EntityRef<Member>>,
        biases: Vec<u64>,
    } = 2,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.target_edit_out",version=1,life=owner)]
pub struct TargetEditOut {
    pub frame: Option<EntityRef<Frame>>,
    pub members: worth_query_decl::BoundedVec<EntityRef<Member>, 4096>,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "assembly.edit", writes(Frame, Member))]
pub struct Edit {
    pub op: TargetEditOp,
}

impl<P> worth_query_host::InstalledAction<P> for Edit
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Frame>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Member>,
{
    type Made = TargetEditOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = TargetEditOut::default();
        match input.op {
            TargetEditOp::SeedMembers { count } => {
                let frame = d.insert(Frame { revision: 0 })?;
                out.frame = Some(frame);
                for position in 0..count {
                    out.members.try_push(d.insert(member(frame, position))?)?;
                }
            }
            TargetEditOp::SetBiases { members, biases } => {
                for (m, bias) in members.into_iter().zip(biases) {
                    d.set(m, Member::BIAS, bias)?;
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Scouted;
    name:"assembly.scouted",


    declare: [Sizes, Frame,Member,Stud,Tag, Scout,ScoutedLayout, Edit, Studs,Tags],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn member(frame: EntityRef<Frame>, position: u64) -> Member {
    Member {
        frame,
        position,
        bias: 0,
    }
}

#[test]
fn a_same_rank_prerequisite_can_wake_the_holder_to_release_its_key() {
    scout_tag(4);
}

#[test]
fn a_contest_remains_when_the_same_rank_prerequisite_misses() {
    scout_tag(5);
}

pub(super) fn scout_tag(length: u64) -> Observation {
    let trace = Arc::new(Mutex::new(Vec::new()));
    let scouting = trace.clone();
    let layouts = trace.clone();
    let home =
        worth_query_open::HomeBuilder::<Scouted>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Scout>(move |r, id, rows| {
                if r.read_field(id, Member::POSITION)? == 1 {
                    let length = r.read_field(id, Member::BIAS)?;
                    scouting.lock().unwrap().push(("scout", length));
                    if length != 0 {
                        rows.put(
                            PlanKey::word("tag"),
                            NewTag {
                                key: text("tag"),
                                length,
                            },
                        )?;
                    }
                }
                Ok(0)
            })
            .bind_row_producer::<ScoutedLayout>(move |r, id, rows| {
                let position = r.read_field(id, Member::POSITION)?;
                layouts.lock().unwrap().push(("layout", position));
                let claims = if position == 0 {
                    r.read_field(id, Member::BIAS)? != 0
                } else {
                    let frame = r.read_field(id, Member::FRAME)?;
                    r.probe::<Sizes>(frame, at_length(4))?.is_empty()
                };
                if claims {
                    rows.put(PlanKey::word("s"), NewStud { position })?;
                }
                Ok(position)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let seeded = s
        .act(Edit {
            op: TargetEditOp::SeedMembers { count: 2 },
        })
        .unwrap();
    let (first, second) = (seeded.members[0], seeded.members[1]);
    let holder = || {
        let pin = s.pin().unwrap();
        let studs = pin.query(Studs).unwrap();
        assert_eq!(studs.rows().len(), 1);
        pin.get_row(studs.rows()[0].id().unwrap())
            .unwrap()
            .unwrap()
            .position
    };
    assert_eq!(holder(), 1);
    let head = s.pin().unwrap().commit();
    trace.lock().unwrap().clear();
    let result = s.act(Edit {
        op: TargetEditOp::SetBiases {
            members: vec![first, second],
            biases: vec![1, length],
        },
    });
    let mut events = trace.lock().unwrap();
    events.dedup();
    let contested = matches!(result, Err(ref e) if e.code() == "REL_CONTESTED_KEY");
    if length == 4 {
        result.unwrap();
        assert_eq!(holder(), 0);
        assert_eq!(*events, [("layout", 0), ("scout", 4), ("layout", 1)]);
    } else {
        assert!(
            matches!(result.map_err(worth_query_host::Error::from).map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(inner)) if matches!(inner.as_ref(), worth_relational::Error::ContestedKey{row:"assembly.stud",subject} if *subject==first.id()))
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(holder(), 1);
        assert_eq!(*events, [("layout", 0), ("scout", 5)]);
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

#[derive(WorthEntity)]
#[worth(name="assembly.note",disclosed_with=Frame,via=frame,emitted_key=PlanKey)]
pub struct Note {
    pub frame: EntityRef<Frame>,
    pub number: u64,
    #[worth(link=About)]
    pub stud: EntityRef<Stud>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="assembly.about",from=Note,to=Stud,max_out=1,on_delete=block)]
pub struct About;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="assembly.bookmark",from=Frame,to=Note,on_delete=detach)]
pub struct Bookmark;

#[derive(WorthQuery)]
#[worth(name="assembly.notes",from=Note,public,order_by(number))]
pub struct Notes;

#[derive(WorthProducer)]
#[worth(name="assembly.layout", subject = Member, output=u64, emits(Stud), rank=Member::POSITION, owner=Member::FRAME, reads(Member::BIAS))]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(name="assembly.annotate", subject = Frame, output=u64, emits(Note), targets(Stud), reads(Frame::REVISION))]
pub struct Annotate;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "assembly.mark_op")]
#[repr(u8)]
pub enum MarkOp {
    Seed = 1,
    BookmarkNote {
        frame: EntityRef<Frame>,
        note: EntityRef<Note>,
    } = 2,
    AdvanceRevision {
        frame: EntityRef<Frame>,
        subject: Option<EntityRef<Member>>,
    } = 3,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.mark_out",version=1,life=owner)]
pub struct MarkOut {
    pub frame: Option<EntityRef<Frame>>,
    pub subject: Option<EntityRef<Member>>,
}

#[worth_query_host::action(name = "assembly.mark", writes(Frame, Member, Bookmark))]
pub fn mark(
    d: &mut worth_query_host::Draft<'_, Annotated, Mark>,
    op: MarkOp,
) -> Result<MarkOut, worth_query_host::Error> {
    let mut out = MarkOut::default();
    match op {
        MarkOp::Seed => {
            let frame = d.insert(Frame { revision: 0 })?;
            let subject = d.insert(member(frame, 0))?;
            out.frame = Some(frame);
            out.subject = Some(subject);
        }
        MarkOp::BookmarkNote { frame, note } => d.relate::<Bookmark>(frame, note)?,
        MarkOp::AdvanceRevision { frame, subject } => {
            if let Some(subject) = subject {
                d.set(subject, Member::BIAS, 1)?;
            }
            d.set(frame, Frame::REVISION, 1)?;
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Annotated;
    name:"assembly.annotated",



    declare: [Frame,Member,Stud,Note, Layout,Annotate, Mark, Notes,Studs, About,Bookmark],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn withdrawing_a_frozen_referrer_detaches_its_authored_link() {
    withdraw(false);
}

#[test]
fn a_departure_at_final_close_detaches_even_when_the_target_is_republished() {
    withdraw(true);
}

pub(super) fn withdraw(republish: bool) -> Observation {
    // The rank posting precedes Layout. The identity-only requester can
    // run in the posting wave and must stay frozen until Layout publishes.
    use std::sync::atomic::{AtomicBool, Ordering};
    let requested = Arc::new(AtomicBool::new(false));
    let seen = requested.clone();
    let home =
        worth_query_open::HomeBuilder::<Annotated>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                assert!(
                    seen.load(Ordering::SeqCst),
                    "identity target ordered callbacks"
                );
                let position = r.read_field(id, Member::BIAS)?;
                rows.put(PlanKey::word("s"), NewStud { position })?;
                Ok(position)
            })
            .bind_row_producer::<Annotate>(move |r, id, rows| {
                let revision = r.read_field(id, Frame::REVISION)?;
                for (key, number) in [("n1", 1), ("n2", 2)] {
                    if number > revision {
                        let stud = rows.target::<Stud>(PlanKey::word("s"))?.into();
                        rows.put(PlanKey::word(key), NewNote { number, stud })?;
                    }
                }
                requested.store(true, Ordering::SeqCst);
                Ok(revision)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let seeded = s.act(Mark { op: MarkOp::Seed }).unwrap();
    let (frame, subject) = (seeded.frame.unwrap(), seeded.subject.unwrap());
    let pin = s.pin().unwrap();
    let notes = pin.query(Notes).unwrap();
    assert_eq!(notes.rows().len(), 2);
    let first = notes.rows()[0].id().unwrap();
    let second = notes.rows()[1].id().unwrap();
    let stud = pin.query(Studs).unwrap().rows()[0].id().unwrap();
    s.act(Mark {
        op: MarkOp::BookmarkNote { frame, note: first },
    })
    .unwrap();
    let marked = || {
        s.pin()
            .unwrap()
            .neighbors::<Bookmark>(frame, 2)
            .unwrap()
            .rows()
            .map(|row| row.id().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(marked(), [first]);
    let head = s.pin().unwrap().commit();
    s.act(Mark {
        op: MarkOp::AdvanceRevision {
            frame,
            subject: republish.then_some(subject),
        },
    })
    .unwrap();
    assert!(marked().is_empty());
    let after = s.pin().unwrap();
    let notes = after.query(Notes).unwrap();
    assert_eq!(notes.rows().len(), 1);
    assert_eq!(notes.rows()[0].id().unwrap(), second);
    assert_eq!(after.get_row(second).unwrap().unwrap().stud, stud);
    assert_eq!(
        after.get_row(stud).unwrap().unwrap().position,
        u64::from(republish)
    );
    Observation {
        callbacks: Vec::new(),
        contested: false,
        changed: after.commit() != head,
        holders: after.query(Studs).unwrap().rows().len(),
        position: after.get_row(stud).unwrap().unwrap().position,
        notes: notes.rows().len(),
        bookmarks: marked().len(),
        bound: after.edge::<About>(second, stud).unwrap(),
    }
}
