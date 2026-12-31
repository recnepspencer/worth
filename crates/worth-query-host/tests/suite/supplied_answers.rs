//! A person supplies the value of a question asked about a part. It lands
//! only while that very question stands on the head the commit reaches, and
//! only once the home's own check admits it.
use std::cell::Cell;

use super::fixture::{clock, config_at, grant, principal, OWNER, SCOPE, VIEWER};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, EvidenceRef, IndexProbe,
    ProducerRefusal, RebacPolicy, SpatialBox, Timestamp, WorthAction, WorthMultikeyIndex,
    WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, AnswerRejection, ChargedBytes, Confined, Draft, Error, GrantTarget, Home, HomeBuilder,
    RamDisk, RamMedia, Run, Session, Standing, UploadedParts, Work,
};

#[derive(WorthSchema)]
#[worth(entity = "floor.part")]
pub struct Part {
    #[worth(sensitive)]
    size: u64,
    note: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "floor.areas", on = Part, spatial(area))]
pub struct Areas;

#[derive(WorthQuery)]
#[worth(query = "floor.parts", from = Part, public, order_by(note), select(note))]
pub struct Parts;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "floor.finding_refusal")]
pub enum Refused {
    #[worth(say = "{measured} is over the size {asked} that was asked about")]
    TooLarge { measured: u64, asked: u64 },
}

/// What an inspector is told: the part's nominal size.
#[derive(WorthProducer)]
#[worth(producer = "floor.size", evaluation = fresh, question = EntityRef<Part>, output = u64, reads(Part::SIZE), memo(Part::SIZE))]
pub struct Size;

#[derive(WorthProducer)]
#[worth(producer = "floor.inspect", uses(Size), question = EntityRef<Part>, evaluation = fresh, output = u64, refusal = Refused,
        reads(Part::SIZE), memo(Part::SIZE))]
pub struct Inspect;

/// How many parts stand near the origin.
#[derive(WorthProducer)]
#[worth(producer = "floor.crowd", question = EntityRef<Part>, evaluation = fresh, output = u64, reads(Part::AREA), probes(Areas), memo(Part::AREA))]
pub struct Crowd;

/// How many parts the inspector can see across the entire floor.
#[derive(WorthProducer)]
#[worth(producer = "floor.inventory", question = EntityRef<Part>, evaluation = fresh, output = u64, reads(Part::NOTE))]
pub struct Inventory;

#[derive(WorthSchema)]
#[worth(entity = "floor.inspection", answers = Inspect)]
pub struct Inspection {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inspect>,
    #[worth(answer = person)]
    pub measured: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "floor.clearance", answers = Crowd)]
pub struct Clearance {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Crowd>,
    #[worth(answer = person)]
    pub clear: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "floor.fixing", answers = Inventory)]
pub struct Fixing {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inventory>,
    #[worth(answer = person)]
    pub sound: Option<u64>,
}

/// Computed by its question, so nobody supplies it.
#[derive(WorthSchema)]
#[worth(entity = "floor.nominal", answers = Inspect)]
pub struct Nominal {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inspect>,
    #[worth(answer)]
    pub size: Option<u64>,
}

#[derive(WorthAction)]
#[worth(
    action = "floor.work",
    writes(Part, Inspection, Clearance, Fixing, Nominal)
)]
pub struct Shift {}

worth_program! {
    pub struct Floor;
    name: "floor", entities: [Part, Inspection, Clearance, Fixing, Nominal],
    queries: [Parts], indexes: [Areas], actions: [Shift], producers: [Size, Inspect, Crowd, Inventory],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type PartRef = EntityRef<Part>;

impl Size {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        part: &EntityRef<Part>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let part = *part;
        r.field(part, Part::SIZE)?
            .present()
            .ok_or(Error::NotFound(part.id()))
            .map_err(Into::into)
    }
}

impl Crowd {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        _: &EntityRef<Part>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let window = SpatialBox::new([0.; 2], [2.; 2])?;
        let near = r.probe_ids::<Areas>(&IndexProbe::overlapping(window)?)?;
        Ok(near.len() as u64)
    }
}

impl Inventory {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        _: &EntityRef<Part>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        Ok(r.query_all(Parts)?.len() as u64)
    }
}

/// A finding that asks the check for more work than any home grants.
const ENDLESS: u64 = 0;

fn within(
    asked: &u64,
    measured: &u64,
    parts: &UploadedParts<'_, Inspection>,
    work: &Work,
) -> Result<(), AnswerRejection<Refused>> {
    assert!(parts.is_empty(), "a person uploads nothing");
    if *measured == ENDLESS {
        // Even a check that swallows its stop admits nothing.
        let _ignored = work.charge(u64::MAX, ChargedBytes::ZERO);
        return Ok(());
    }
    if measured > asked {
        return Err(AnswerRejection::refused(Refused::TooLarge {
            measured: *measured,
            asked: *asked,
        }));
    }
    Ok(())
}

fn builder(
    disk: &RamDisk,
    time: std::sync::Arc<worth_query_host::ManualClock>,
) -> HomeBuilder<Floor> {
    Home::<Floor>::builder(RamMedia::new(disk), config_at(time))
        .recipe::<Size>(Size::evaluate)
        .recipe::<Inspect>(|r, subject| match r.ask::<Size>(subject)? {
            worth_query_decl::Answer::Answered(value) => Ok(value),
            worth_query_decl::Answer::Declined(never) => match never {},
        })
        .recipe::<Crowd>(Crowd::evaluate)
        .recipe::<Inventory>(Inventory::evaluate)
}

fn checked(builder: HomeBuilder<Floor>) -> HomeBuilder<Floor> {
    builder
        .admit_answer::<Inspection>(within)
        .admit_answer::<Clearance>(|_, _, _, _| Ok(()))
        .admit_answer::<Fixing>(|_, _, _, _| Ok(()))
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x + 1.; 2]).unwrap()
}

fn part(size: u64) -> Part {
    Part {
        size,
        note: 0,
        area: area(10.),
        until: Timestamp::from_unix_micros(90_000_000),
    }
}

struct World {
    home: Home<Floor>,
    s: Session<Floor>,
    part: PartRef,
    time: std::sync::Arc<worth_query_host::ManualClock>,
}

impl World {
    fn new() -> Self {
        let time = clock();
        let home = checked(builder(&RamDisk::new(), time.clone()))
            .open()
            .unwrap()
            .0;
        let s = home.session(principal(&home, "owner", OWNER)).unwrap();
        let part = s
            .act(Run::fresh(s.principal(), Shift {}), |d, _| {
                d.insert(part(7))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        Self {
            home,
            s,
            part,
            time,
        }
    }

    fn act<T>(
        &self,
        f: impl FnMut(&mut Draft<'_, Floor, Shift>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        act_as(&self.s, self.part.id(), f)
    }

    fn size(&self, size: u64) {
        self.act(|d| d.set(self.part, Part::SIZE, size)).unwrap();
    }

    fn ask(&self) -> EntityRef<Inspection> {
        self.act(|d| Ok(d.request_answer::<Inspection>(self.part)?.row()))
            .unwrap()
    }

    /// Answers `row` acting on the row itself.
    fn answer(&self, row: EntityRef<Inspection>, value: u64) -> Result<(), Error> {
        act_as(&self.s, row.id(), |d| d.answer(row, value))
    }

    fn standing(&self, row: EntityRef<Inspection>) -> String {
        standing(&self.s, row)
    }
}

fn act_as<T>(
    s: &Session<Floor>,
    subject: worth_query_decl::EntityId,
    mut f: impl FnMut(&mut Draft<'_, Floor, Shift>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act(Run::fresh(subject, Shift {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn standing(s: &Session<Floor>, row: EntityRef<Inspection>) -> String {
    match s.pin().unwrap().standing(row).unwrap() {
        None => "absent".into(),
        Some(Standing::Open) => "open".into(),
        Some(Standing::Current(found)) => format!("current {}", found.value()),
        Some(Standing::Retired(found)) => format!("retired {:?}", found.historical()),
        Some(Standing::Expired { .. }) => "expired".into(),
    }
}

fn closed<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::AnswerClosed(_))), "{result:?}");
}

/// A refusal of a real home's check, for the suite that rules on refusals.
pub fn refusal() -> Error {
    let w = World::new();
    let row = w.ask();
    w.answer(row, 8).unwrap_err()
}

#[test]
fn a_value_edited_there_and_back_closes_the_question_and_asking_again_opens_another() {
    let w = World::new();
    let row = w.ask();
    assert_eq!(w.standing(row), "open");
    w.size(9);
    w.size(7);
    closed(w.answer(row, 6));
    assert_eq!(w.standing(row), "retired None");
    let again = w.ask();
    assert_ne!(again, row);
    w.act(|d| d.set(w.part, Part::NOTE, 1)).unwrap();
    w.answer(again, 6).unwrap();
    assert_eq!(w.standing(again), "current 6");
    closed(w.answer(again, 6));
}

#[test]
fn a_member_that_came_and_went_closes_a_question_about_membership() {
    let w = World::new();
    let ask = || {
        w.act(|d| Ok(d.request_answer::<Fixing>(w.part)?.row()))
            .unwrap()
    };
    let (kept, crossed) = (ask(), ask());
    w.act(|d| d.answer(kept, 1)).unwrap();
    let other = w.act(|d| d.insert(part(1))).unwrap();
    w.act(|d| d.delete(other)).unwrap();
    closed(w.act(|d| d.answer(crossed, 1)));
    let again = ask();
    w.act(|d| d.answer(again, 1)).unwrap();
}

#[test]
fn a_part_that_crossed_the_area_and_left_closes_a_question_about_the_area() {
    let w = World::new();
    let other = w.act(|d| d.insert(part(1))).unwrap();
    let ask = || {
        w.act(|d| Ok(d.request_answer::<Clearance>(w.part)?.row()))
            .unwrap()
    };
    let place = |x| w.act(|d| d.set(other, Part::AREA, area(x))).unwrap();
    let beside = ask();
    place(5.);
    place(10.);
    w.act(|d| d.answer(beside, 1)).unwrap();
    let crossed = ask();
    place(1.);
    place(10.);
    closed(w.act(|d| d.answer(crossed, 1)));
    let again = ask();
    w.act(|d| d.answer(again, 1)).unwrap();
}

#[test]
fn undoing_the_edit_reopens_the_question_it_closed() {
    let w = World::new();
    let row = w.ask();
    w.size(9);
    closed(w.answer(row, 6));
    w.s.undo(&w.s.branch_head().unwrap()).unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

mod answer_guards;
