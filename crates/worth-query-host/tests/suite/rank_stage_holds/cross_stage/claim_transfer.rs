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
#[worth(producer="assembly.layout", subject = Member, output=u64, emits(Stud), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{AFTER, BIAS, FRAME, HOST, PLAN, POSITION}, Stud::FRAME), reads_earlier(Peg::LENGTH), probes_earlier(Lengths))]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(producer="assembly.raise", subject = Member, output=u64, emits(Peg), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, PEGS, POSITION}, Stud::POSITION, Peg::FRAME))]
pub struct Raise;

#[derive(WorthAction)]
#[worth(action = "assembly.edit", writes(Frame, Member))]
pub struct Edit {}

worth_program! {
    pub struct Assembly;
    name:"assembly.frame",
    entities:[Frame,Member,Stud,Peg],
    indexes:[Lengths],
    actions:[Edit],
    producers:[Layout,Raise],
    queries:[Studs,Pegs],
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
