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

#[derive(WorthAction)]
#[worth(name = "assembly.edit", writes(Frame, Member))]
pub struct Edit {}

worth_program! {
    pub struct Scouted;
    name:"assembly.scouted",
    entities:[Frame,Member,Stud,Tag],
    indexes:[Sizes],
    actions:[Edit],
    producers:[Scout,ScoutedLayout],
    queries:[Studs,Tags],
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
                    r.probe::<Sizes>(frame, &at_length(4))?.is_empty()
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
    let ((first, second), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let frame = d.insert(Frame { revision: 0 })?;
            Ok((d.insert(member(frame, 0))?, d.insert(member(frame, 1))?))
        })
        .and_then(Acted::executed)
        .unwrap();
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
    let result = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.set(first, Member::BIAS, 1)?;
            d.set(second, Member::BIAS, length)
        })
        .and_then(Acted::executed);
    let mut events = trace.lock().unwrap();
    events.dedup();
    let contested = matches!(result, Err(ref e) if e.code() == "REL_CONTESTED_KEY");
    if length == 4 {
        result.unwrap();
        assert_eq!(holder(), 0);
        assert_eq!(*events, [("layout", 0), ("scout", 4), ("layout", 1)]);
    } else {
        assert!(
            matches!(result.map_err(worth_query_runtime::error_into_inner),Err(worth_query_runtime::ErrorInner::ContestedKey{row:"assembly.stud",subject}) if subject==first.id())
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

#[derive(WorthAction)]
#[worth(name = "assembly.mark", writes(Frame, Member, Bookmark))]
pub struct Mark {}

worth_program! {
    pub struct Annotated;
    name:"assembly.annotated",
    entities:[Frame,Member,Stud,Note],
    relations:[About,Bookmark],
    actions:[Mark],
    producers:[Layout,Annotate],
    queries:[Notes,Studs],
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
    let ((frame, subject), _) = s
        .act(Run::fresh(who, Mark {}), |d, _| {
            let frame = d.insert(Frame { revision: 0 })?;
            Ok((frame, d.insert(member(frame, 0))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let notes = pin.query(Notes).unwrap();
    assert_eq!(notes.rows().len(), 2);
    let first = notes.rows()[0].id().unwrap();
    let second = notes.rows()[1].id().unwrap();
    let stud = pin.query(Studs).unwrap().rows()[0].id().unwrap();
    s.act(Run::fresh(who, Mark {}), |d, _| {
        d.relate::<Bookmark>(frame, first)
    })
    .and_then(Acted::executed)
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
    s.act(Run::fresh(who, Mark {}), |d, _| {
        if republish {
            d.set(subject, Member::BIAS, 1)?;
        }
        d.set(frame, Frame::REVISION, 1)
    })
    .and_then(Acted::executed)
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
