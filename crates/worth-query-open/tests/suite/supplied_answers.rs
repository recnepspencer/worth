//! A person supplies the value of a question asked about a part. It lands
//! only while that very question stands on the head the commit reaches, and
//! only once the home's own check admits it.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_host::SnapshotRead;

use super::fixture::{clock, config_at, grant, principal, OWNER, SCOPE, VIEWER};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, EvidenceRef, ProducerRefusal,
    RebacPolicy, SpatialBox, Timestamp, WorthEntity, WorthIndex, WorthQuery,
};
use worth_query_host::{
    Acted, ChargedBytes, Confined, Draft, Error, GrantTarget, Home, InstalledAction, Run, Session,
    Standing, Work,
};
use worth_query_open::{AnswerRejection, HomeBuilder, RamDisk, RamMedia, UploadedParts};

#[derive(WorthEntity)]
#[worth(name = "floor.part")]
pub struct Part {
    #[worth(sensitive)]
    size: u64,
    note: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthIndex)]
#[worth(name = "floor.areas", on = Part, spatial(area))]
pub struct Areas;

#[derive(WorthQuery)]
#[worth(name = "floor.parts", from = Part, public, order_by(note), select(note))]
pub struct Parts;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "floor.finding_refusal")]
pub enum Refused {
    #[worth(say = "{measured} is over the size {asked} that was asked about")]
    TooLarge { measured: u64, asked: u64 },
}

/// What an inspector is told: the part's nominal size.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "floor.size", question = EntityRef<Part>, output = u64, reads(Part::SIZE), memo(Part::SIZE))]
pub struct Size;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "floor.inspect", uses(Size), question = EntityRef<Part>, output = u64, refusal = Refused,
        reads(Part::SIZE), memo(Part::SIZE))]
pub struct Inspect;

/// How many parts stand near the origin.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "floor.crowd", question = EntityRef<Part>, output = u64, reads(Part::AREA), probes(Areas), memo(Part::AREA))]
pub struct Crowd;

/// How many parts the inspector can see across the entire floor.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "floor.inventory", question = EntityRef<Part>, output = u64, reads(Part::NOTE))]
pub struct Inventory;

#[derive(WorthEntity)]
#[worth(name = "floor.inspection", answers = Inspect)]
pub struct Inspection {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inspect>,
    #[worth(answer = person)]
    pub measured: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "floor.clearance", answers = Crowd)]
pub struct Clearance {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Crowd>,
    #[worth(answer = person)]
    pub clear: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "floor.fixing", answers = Inventory)]
pub struct Fixing {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inventory>,
    #[worth(answer = person)]
    pub sound: Option<u64>,
}

/// Computed by its question, so nobody supplies it.
#[derive(WorthEntity)]
#[worth(name = "floor.nominal", answers = Inspect)]
pub struct Nominal {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Inspect>,
    #[worth(answer)]
    pub size: Option<u64>,
}

#[derive(Clone, Default)]
pub struct FloorRace {
    pub attempts: Arc<AtomicUsize>,
    pub on_first: Arc<Mutex<Option<(Home<Floor>, EntityId, PartRef, bool)>>>,
}

#[worth_query_host::action(name = "floor.act_new", writes(Part))]
pub fn act_new(d: &mut Draft<'_, Floor, ActNew>, size: u64) -> Result<PartRef, Error> {
    d.insert(part(size))
}

#[worth_query_host::action(name = "floor.delete_part", writes(Part))]
pub fn delete_part(d: &mut Draft<'_, Floor, DeletePart>, part: PartRef) -> Result<(), Error> {
    d.delete(part)
}

#[worth_query_host::action(name = "floor.set_size", writes(Part))]
pub fn set_size(d: &mut Draft<'_, Floor, SetSize>, part: PartRef, size: u64) -> Result<(), Error> {
    d.set(part, Part::SIZE, size)
}

#[worth_query_host::action(name = "floor.set_note", writes(Part))]
pub fn set_note(d: &mut Draft<'_, Floor, SetNote>, part: PartRef, note: u64) -> Result<(), Error> {
    d.set(part, Part::NOTE, note)
}

#[worth_query_host::action(name = "floor.set_area", writes(Part))]
pub fn set_area(
    d: &mut Draft<'_, Floor, SetArea>,
    part: PartRef,
    x: worth_query_decl::CanonicalF64,
) -> Result<(), Error> {
    d.set(part, Part::AREA, area(x.to_f64()))
}

#[worth_query_host::action(name = "floor.ask_inspection", subject = part, writes(Inspection))]
pub fn ask_inspection(
    d: &mut Draft<'_, Floor, AskInspection>,
    part: PartRef,
) -> Result<EntityRef<Inspection>, Error> {
    Ok(d.request_answer::<Inspection>(part)?.row())
}

#[worth_query_host::action(name = "floor.ask_under", subject = frame, writes(Inspection))]
pub fn ask_under(
    d: &mut Draft<'_, Floor, AskUnder>,
    frame: PartRef,
    requested: PartRef,
) -> Result<EntityRef<Inspection>, Error> {
    let _ = frame;
    Ok(d.request_answer::<Inspection>(requested)?.row())
}

#[worth_query_host::action(name = "floor.ask_pair", subject = first, writes_from(AskInspection, AskUnder))]
pub fn ask_pair(
    d: &mut Draft<'_, Floor, AskPair>,
    first: PartRef,
    second: PartRef,
    requested: PartRef,
) -> Result<(EntityRef<Inspection>, EntityRef<Inspection>), Error> {
    Ok((
        d.subaction(AskInspection { part: first })?,
        d.subaction(AskUnder {
            frame: second,
            requested,
        })?,
    ))
}

#[worth_query_host::action(name = "floor.create_and_ask", writes(Part, Inspection))]
pub fn create_and_ask(d: &mut Draft<'_, Floor, CreateAndAsk>, size: u64) -> Result<(), Error> {
    let subject = d.insert(part(size))?;
    d.request_answer::<Inspection>(subject)?;
    Ok(())
}

#[worth_query_host::action(name = "floor.ask_clearance", subject = part, writes(Clearance))]
pub fn ask_clearance(
    d: &mut Draft<'_, Floor, AskClearance>,
    part: PartRef,
) -> Result<EntityRef<Clearance>, Error> {
    Ok(d.request_answer::<Clearance>(part)?.row())
}

#[worth_query_host::action(name = "floor.ask_fixing", subject = part, writes(Fixing))]
pub fn ask_fixing(
    d: &mut Draft<'_, Floor, AskFixing>,
    part: PartRef,
) -> Result<EntityRef<Fixing>, Error> {
    Ok(d.request_answer::<Fixing>(part)?.row())
}

#[worth_query_host::action(name = "floor.answer_inspection", subject = row, writes(Inspection), with = FloorRace)]
pub fn answer_inspection(
    d: &mut Draft<'_, Floor, AnswerInspection>,
    race: &FloorRace,
    row: EntityRef<Inspection>,
    value: u64,
    trigger_race: bool,
) -> Result<(), Error> {
    if trigger_race && race.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
        let trigger = race.on_first.lock().unwrap().clone();
        if let Some((home, who, part, size_moves)) = trigger {
            let rival = home.session(who).unwrap();
            for v in [9, 7] {
                act(&rival, SetNote { part, note: v })?;
                if size_moves {
                    act(&rival, SetSize { part, size: v })?;
                }
            }
        }
    }
    d.answer(row, value)
}

#[worth_query_host::action(name = "floor.answer_and_move", subject = row, writes(Inspection, Part))]
pub fn answer_and_move(
    d: &mut Draft<'_, Floor, AnswerAndMove>,
    row: EntityRef<Inspection>,
    part: PartRef,
    value: u64,
    new_size: u64,
) -> Result<(), Error> {
    d.answer(row, value)?;
    d.set(part, Part::SIZE, new_size)
}

#[worth_query_host::action(name = "floor.answer_clearance", subject = row, writes(Clearance))]
pub fn answer_clearance(
    d: &mut Draft<'_, Floor, AnswerClearance>,
    row: EntityRef<Clearance>,
    value: u64,
) -> Result<(), Error> {
    d.answer(row, value)
}

#[worth_query_host::action(name = "floor.answer_fixing", subject = row, writes(Fixing))]
pub fn answer_fixing(
    d: &mut Draft<'_, Floor, AnswerFixing>,
    row: EntityRef<Fixing>,
    value: u64,
) -> Result<(), Error> {
    d.answer(row, value)
}

#[worth_query_host::action(name = "floor.rely_inspection", reads(Inspection), writes(Part))]
pub fn rely_inspection(
    d: &mut Draft<'_, Floor, RelyInspection>,
    row: EntityRef<Inspection>,
) -> Result<u64, Error> {
    d.read_answer(row)
}

worth_program! {
    pub struct Floor;
    name: "floor",
    resources: [FloorRace],


    declare: [
        Areas, Part, Inspection, Clearance, Fixing, Nominal,
        ActNew, DeletePart, SetSize, SetNote, SetArea,
        AskInspection, AskUnder, AskPair, CreateAndAsk, AskClearance, AskFixing,
        AnswerInspection, AnswerAndMove, AnswerClearance, AnswerFixing, RelyInspection,
        Parts, Size, Inspect, Crowd, Inventory
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type PartRef = EntityRef<Part>;

impl Size {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        part: &EntityRef<Part>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let part = *part;
        r.field(part, Part::SIZE)?
            .present()
            .ok_or_else(|| worth_query_host::Error::not_found_entity(part.id()))
            .map_err(Into::into)
    }
}

impl Crowd {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        _: &EntityRef<Part>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let window = SpatialBox::new([0.; 2], [2.; 2])?;
        let near = r.probe_ids::<Areas>(window)?;
        Ok(near.len() as u64)
    }
}

impl Inventory {
    fn evaluate(
        r: &Confined<'_, Floor, Self>,
        _: &EntityRef<Part>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        Ok(r.query_with(Parts, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len() as u64)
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
    time: std::sync::Arc<worth_query_open::ManualClock>,
    race: FloorRace,
) -> HomeBuilder<Floor> {
    worth_query_open::HomeBuilder::<Floor>::new(RamMedia::new(disk), config_at(time))
        .provide(race)
        .bind_recipe::<Size>(Size::evaluate)
        .bind_recipe::<Inspect>(|r, subject| match r.ask::<Size>(subject)? {
            worth_query_decl::Answer::Answered(value) => Ok(value),
            worth_query_decl::Answer::Declined(never) => match never {},
        })
        .bind_recipe::<Crowd>(Crowd::evaluate)
        .bind_recipe::<Inventory>(Inventory::evaluate)
}

fn checked(builder: HomeBuilder<Floor>) -> HomeBuilder<Floor> {
    builder
        .bind_answer_check::<Inspection>(within)
        .bind_answer_check::<Clearance>(|_, _, _, _| Ok(()))
        .bind_answer_check::<Fixing>(|_, _, _, _| Ok(()))
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x + 1.; 2]).unwrap()
}

fn part(size: u64) -> Part {
    Part {
        size,
        note: 0,
        area: area(10.),
        until: Timestamp::from_unix_micros(61_000_000),
    }
}

struct World {
    home: Home<Floor>,
    s: Session<Floor>,
    part: PartRef,
    time: std::sync::Arc<worth_query_open::ManualClock>,
    race: FloorRace,
}

impl World {
    fn new() -> Self {
        let time = clock();
        let race = FloorRace::default();
        let home = checked(builder(&RamDisk::new(), time.clone(), race.clone()))
            .open()
            .unwrap()
            .0;
        let s = home.session(principal(&home, "owner", OWNER)).unwrap();
        let part = act(&s, ActNew { size: 7 }).unwrap();
        Self {
            home,
            s,
            part,
            time,
            race,
        }
    }

    fn size(&self, size: u64) {
        act(
            &self.s,
            SetSize {
                part: self.part,
                size,
            },
        )
        .unwrap();
    }

    fn ask(&self) -> EntityRef<Inspection> {
        act(&self.s, AskInspection { part: self.part }).unwrap()
    }

    /// Answers `row`.
    fn answer(&self, row: EntityRef<Inspection>, value: u64) -> Result<(), Error> {
        act(
            &self.s,
            AnswerInspection {
                row,
                value,
                trigger_race: false,
            },
        )
    }

    fn standing(&self, row: EntityRef<Inspection>) -> String {
        standing(&self.s, row)
    }
}

fn act<A>(s: &Session<Floor>, input: A) -> Result<A::Output, Error>
where
    Floor: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Floor, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    s.act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn standing(s: &Session<Floor>, row: EntityRef<Inspection>) -> String {
    match s.pin().unwrap().standing(row).unwrap() {
        None => "absent".into(),
        Some(Standing::Open) => "open".into(),
        Some(Standing::Current { value: found, .. }) => format!("current {}", found),
        Some(Standing::Retired { historical: found }) => format!("retired {:?}", found),
        Some(Standing::Expired { .. }) => "expired".into(),
    }
}

fn closed<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "HOST_ANSWER_CLOSED"),
        "{result:?}"
    );
}

#[test]
fn reading_answer_arms_its_nested_expiry_and_refuses_late_use() {
    use worth_query_host::{Accepted, DisplayFrame};
    let w = World::new();
    let row = w.ask();
    w.answer(row, 6).unwrap();
    let mut display = w.s.live_display().unwrap();
    let DisplayFrame::Offered(first) = display.poll().unwrap() else {
        panic!("initial offer")
    };
    assert!(matches!(
        first.shown().pin().standing(row).unwrap(),
        Some(Standing::Current { value: 6, .. })
    ));
    assert_eq!(display.accept(first).unwrap(), Accepted::Shown);
    assert_eq!(
        display.next_wake().unwrap(),
        Some(Timestamp::from_unix_micros(61_000_000))
    );
    w.time.advance(std::time::Duration::from_secs(61)).unwrap();
    let DisplayFrame::Offered(next) = display.poll().unwrap() else {
        panic!("expiry wake")
    };
    assert!(matches!(
        next.shown().pin().standing(row).unwrap(),
        Some(Standing::Expired { .. })
    ));
    assert_eq!(display.accept(next).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), None);
    assert!(act(&w.s, RelyInspection { row }).is_err());
}

#[test]
fn composed_questions_witness_only_their_own_subject() {
    let w = World::new();
    let second = act(&w.s, ActNew { size: 11 }).unwrap();
    let before = w.s.branch_head().unwrap();
    let wrong = act(
        &w.s,
        AskPair {
            first: w.part,
            second,
            requested: w.part,
        },
    )
    .unwrap_err();
    assert_eq!(wrong.code(), "REL_UNKNOWN_ENTITY");
    assert_eq!(w.s.branch_head().unwrap(), before);
    let (a, b) = act(
        &w.s,
        AskPair {
            first: w.part,
            second,
            requested: second,
        },
    )
    .unwrap();
    assert_ne!(a, b);
    w.size(8);
    closed(w.answer(a, 6));
    w.answer(b, 11).unwrap();
    assert_eq!(w.standing(b), "current 11");
}

#[test]
fn unborn_question_subject_refuses_before_reading_the_parent() {
    let w = World::new();
    let error = act(&w.s, CreateAndAsk { size: 3 }).unwrap_err();
    assert_eq!(error.code(), "HOST_UNBORN_QUESTION_SUBJECT");
    assert!(error
        .to_string()
        .contains("commit the subject first, then ask in the next action"));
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
    act(
        &w.s,
        SetNote {
            part: w.part,
            note: 1,
        },
    )
    .unwrap();
    w.answer(again, 6).unwrap();
    assert_eq!(w.standing(again), "current 6");
    closed(w.answer(again, 6));
}

#[test]
fn a_member_that_came_and_went_closes_a_question_about_membership() {
    let w = World::new();
    let ask = || act(&w.s, AskFixing { part: w.part }).unwrap();
    let (kept, crossed) = (ask(), ask());
    act(
        &w.s,
        AnswerFixing {
            row: kept,
            value: 1,
        },
    )
    .unwrap();
    let other = act(&w.s, ActNew { size: 1 }).unwrap();
    act(&w.s, DeletePart { part: other }).unwrap();
    closed(act(
        &w.s,
        AnswerFixing {
            row: crossed,
            value: 1,
        },
    ));
    let again = ask();
    act(
        &w.s,
        AnswerFixing {
            row: again,
            value: 1,
        },
    )
    .unwrap();
}

#[test]
fn a_part_that_crossed_the_area_and_left_closes_a_question_about_the_area() {
    let w = World::new();
    let other = act(&w.s, ActNew { size: 1 }).unwrap();
    let ask = || act(&w.s, AskClearance { part: w.part }).unwrap();
    let place = |x: f64| {
        act(
            &w.s,
            SetArea {
                part: other,
                x: worth_query_decl::CanonicalF64::from_f64(x).unwrap(),
            },
        )
        .unwrap()
    };
    let beside = ask();
    place(5.);
    place(10.);
    act(
        &w.s,
        AnswerClearance {
            row: beside,
            value: 1,
        },
    )
    .unwrap();
    let crossed = ask();
    place(1.);
    place(10.);
    closed(act(
        &w.s,
        AnswerClearance {
            row: crossed,
            value: 1,
        },
    ));
    let again = ask();
    act(
        &w.s,
        AnswerClearance {
            row: again,
            value: 1,
        },
    )
    .unwrap();
}

#[test]
fn undoing_the_edit_reopens_the_question_it_closed() {
    let w = World::new();
    let row = w.ask();
    w.size(9);
    closed(w.answer(row, 6));
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

mod answer_guards;
