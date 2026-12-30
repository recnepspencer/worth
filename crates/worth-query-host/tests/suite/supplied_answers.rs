//! A person supplies the value of a question asked about a part. It lands
//! only while that very question stands on the head the commit reaches, and
//! only once the home's own check admits it.
use std::cell::Cell;

use super::fixture::{clock, config_at, grant, principal, OWNER, SCOPE, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, ProducerRefusal, RebacPolicy,
    SpatialBox, WorthAction, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, AnswerRejection, ChargedBytes, Confined, Draft, Error, GrantTarget, Home,
    HomeBuilder, IndexProbe, RamDisk, RamMedia, Run, Session, Standing, Timestamp, UploadedParts,
    Work,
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
            .act::<Shift, _>(Run::Fresh, s.principal(), None, |d| d.insert(part(7)))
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
        self.act(|d| Ok(d.ask::<Inspection>(self.part)?.row()))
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
    subject: worth_query_host::EntityId,
    f: impl FnMut(&mut Draft<'_, Floor, Shift>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act::<Shift, _>(Run::Fresh, subject, None, f)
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
    let ask = || w.act(|d| Ok(d.ask::<Fixing>(w.part)?.row())).unwrap();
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
    let ask = || w.act(|d| Ok(d.ask::<Clearance>(w.part)?.row())).unwrap();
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
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

#[test]
fn an_edit_that_wins_the_race_is_judged_when_the_answer_retries() {
    for size_moves in [true, false] {
        let w = World::new();
        let row = w.ask();
        let rival = w.home.session(w.s.principal()).unwrap();
        let attempts = Cell::new(0);
        let landed = w.act(|d| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                // The rival lands there and back after this attempt began.
                for value in [9, 7] {
                    act_as(&rival, w.part.id(), |d| d.set(w.part, Part::NOTE, value))?;
                    if size_moves {
                        act_as(&rival, w.part.id(), |d| d.set(w.part, Part::SIZE, value))?;
                    }
                }
            }
            d.answer(row, 6)
        });
        assert_eq!(attempts.get(), 2);
        if size_moves {
            closed(landed);
            assert_eq!(w.standing(row), "retired None");
        } else {
            landed.unwrap();
            assert_eq!(w.standing(row), "current 6");
        }
    }
}

#[test]
fn a_draft_cannot_move_what_the_question_read_as_it_answers() {
    let w = World::new();
    let row = w.ask();
    let moved = w.act(|d| {
        d.answer(row, 6)?;
        d.set(w.part, Part::SIZE, 8)
    });
    assert!(
        matches!(moved, Err(Error::Relational(ref e)) if matches!(**e, worth_relational::Error::AskedThenChanged)),
        "{moved:?}"
    );
    assert_eq!(w.standing(row), "open");
}

#[test]
fn the_check_refuses_with_its_typed_reason_and_a_stop_is_never_a_verdict() {
    let w = World::new();
    let row = w.ask();
    let Err(Error::AnswerRefused(refusal)) = w.answer(row, 8) else {
        panic!("expected the declared refusal")
    };
    let reason = Refused::TooLarge {
        measured: 8,
        asked: 7,
    };
    assert_eq!(refusal.reason::<Inspection>(), Some(reason));
    assert_eq!(refusal.reason::<Nominal>(), None);
    assert_eq!(w.standing(row), "open");
    let stopped = w.answer(row, ENDLESS).unwrap_err();
    assert!(matches!(stopped, Error::Exec(_)), "{stopped:?}");
    assert_eq!(w.standing(row), "open");
    w.answer(row, 7).unwrap();
}

#[test]
fn the_clock_closes_a_question_that_expired_without_a_commit() {
    let w = World::new();
    let (row, late) = (w.ask(), w.ask());
    w.answer(row, 6).unwrap();
    w.time.advance(std::time::Duration::from_secs(89)).unwrap();
    closed(w.answer(late, 6));
}

/// An answerer needs to see all the question read and to write its subject.
/// One who may not see it cannot tell the row from one never asked.
#[test]
fn only_a_writer_who_sees_everything_the_question_read_can_answer() {
    let w = World::new();
    let row = w.ask();
    let blind = principal(&w.home, "blind", &[Ability::Read, Ability::Write]);
    let blind = w.home.session(blind).unwrap();
    let absent = EntityRef::<Inspection>::keyed(SCOPE, b"never asked");
    let told = |row: EntityRef<Inspection>| {
        let error = act_as(&blind, w.part.id(), |d| d.answer(row, 6)).unwrap_err();
        assert!(matches!(error, Error::NotFound(id) if id == row.id()));
        error
            .to_string()
            .replace(&format!("{:?}", row.id()), "row")
            .replace(&row.id().to_string(), "row")
    };
    assert_eq!(told(row), told(absent));
    let reader = principal(&w.home, "reader", VIEWER);
    grant(
        &w.home,
        ("reader sees sizes", reader),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    let reader = w.home.session(reader).unwrap();
    assert_eq!(standing(&reader, row), "open");
    let refused = act_as(&reader, w.part.id(), |d| d.answer(row, 6));
    assert!(
        matches!(refused, Err(Error::NotFound(id)) if id == row.id()),
        "{refused:?}"
    );
    let editor = principal(&w.home, "editor", super::fixture::EDITOR);
    let editor = w.home.session(editor).unwrap();
    act_as(&editor, row.id(), |d| d.answer(row, 6)).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

#[test]
fn a_supplied_value_survives_a_crash_and_is_relied_on_until_it_retires() {
    let w = World::new();
    let row = w.ask();
    w.act(|d| match d.rely_on(row) {
        Err(Error::NotFound(id)) if id == row.id() => Ok(()),
        other => panic!("an open question answered {other:?}"),
    })
    .unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.act(|d| d.rely_on(row)).unwrap(), 6);
    w.size(9);
    assert!(w.act(|d| d.rely_on(row)).is_err());
    assert_eq!(w.standing(row), "retired Some(6)");
}

/// Without a check a supplied value would land unexamined, so a home whose
/// checks do not match its program refuses to open.
#[test]
fn a_home_opens_only_with_one_check_for_each_supplied_answer() {
    let open = |register: fn(HomeBuilder<Floor>) -> HomeBuilder<Floor>| {
        register(builder(&RamDisk::new(), clock())).open().map(drop)
    };
    let named = |result: Result<(), Error>| match result {
        Err(Error::Unsupported { item, .. }) => item,
        other => panic!("expected a refusal to open, not {other:?}"),
    };
    assert_eq!(named(open(|b| b)), "floor.inspection");
    assert_eq!(
        named(open(|b| b.admit_answer::<Inspection>(within))),
        "floor.clearance"
    );
    assert_eq!(
        named(open(|b| checked(b).admit_answer::<Inspection>(within))),
        "floor.inspection"
    );
    assert_eq!(
        named(open(
            |b| checked(b).admit_answer::<Nominal>(|_, _, _, _| Ok(()))
        )),
        "floor.nominal"
    );
    open(checked).unwrap();
}

#[test]
fn writing_another_part_never_authorizes_asking_about_a_read_only_part() {
    let w = World::new();
    let other = w.act(|d| d.insert(part(8))).unwrap();
    let reader = principal(&w.home, "operator", VIEWER);
    grant(
        &w.home,
        ("operator commits", reader),
        &[Ability::Commit],
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    grant(
        &w.home,
        ("inspect sizes", reader),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    grant(
        &w.home,
        ("edit one", reader),
        &[Ability::Write],
        GrantTarget::Entity(w.part.id()),
    );
    let operator = w.home.session(reader).unwrap();
    let ask = |subject| {
        act_as(&operator, w.part.id(), |d| {
            Ok(d.ask::<Inspection>(subject)?.row())
        })
    };
    let allowed = ask(w.part).unwrap();
    act_as(&operator, w.part.id(), |d| d.answer(allowed, 6)).unwrap();
    assert!(ask(other).is_err());
    let row = act_as(&w.s, other.id(), |d| Ok(d.ask::<Inspection>(other)?.row())).unwrap();
    assert!(act_as(&operator, w.part.id(), |d| d.answer(row, 6)).is_err());
    act_as(&w.s, other.id(), |d| d.answer(row, 6)).unwrap();
}

#[test]
fn a_keyed_ask_replays_its_receipt_after_undo_without_minting_another_row() {
    let w = World::new();
    let ask = || {
        w.s.act::<Shift, _>(
            Run::Keyed {
                key: worth_query_host::RunKey::unbounded([9; 32]),
                request: [8; 32],
            },
            w.part.id(),
            None,
            |d| Ok(d.ask::<Inspection>(w.part)?.row()),
        )
    };
    let (row, _) = ask().and_then(Acted::executed).unwrap();
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    let before = w.s.branch_head().unwrap();
    assert!(matches!(ask(), Ok(Acted::Replayed { .. })));
    assert_eq!(w.s.branch_head().unwrap(), before);
    assert!(w.s.pin().unwrap().standing(row).unwrap().is_none());
}
