//! The case producer receives the references issued by the asking session.
use super::super::fixture::{budget, config_at, SCOPE};
use crate::suite::one_job::on_pin;
use std::{num::NonZeroU8, sync::Arc};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, Declares, EntityRef, ExactSum, FoldLaw, Producer,
    QuorumExpr, RebacPolicy, Reduced, WorthAction, WorthFold, WorthProducer, WorthRecipe,
    WorthSchema,
};
use worth_query_host::{
    Acted, ActionPlan, AnswerRef, CancellationSource, Draft, Error, Home, ManualClock, RamDisk,
    RamMedia, Run, Session, Timestamp,
};

#[derive(WorthSchema)]
#[worth(entity = "release.part")]
pub struct Part {
    pub(super) diameter: u64,
    pub(super) margin: u64,
    pub(super) color: u64,
    pub(super) analysis: u64,
    pub(super) evidence: [u8; 32],
    pub(super) released: bool,
    pub(super) private: u64,
    pub(super) expires: Timestamp,
    #[worth(valid_until)]
    until: Option<Timestamp>,
}

#[derive(WorthSchema)]
#[worth(entity = "release.case", version = 3)]
pub struct Basis {
    diameter: u64,
    acceptable: bool,
    #[worth(sensitive)]
    private: u64,
    #[worth(valid_until)]
    expires: Timestamp,
}

#[derive(WorthAction)]
#[worth(action = "release.edit", writes(Part, Station))]
pub struct Edit {}

#[derive(WorthSchema)]
#[worth(entity = "release.station")]
pub struct Station {
    name: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "release.link", from = Station, to = Station, acyclic)]
pub struct Link;

/// The stations joined below one.
#[derive(WorthFold)]
#[worth(fold = "release.joined", along = Link, node(Station::NAME), summary = ExactSum<u8>)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Whether links join anything for a part, none of which is of it.
#[derive(WorthProducer)]
#[worth(producer = "release.links", evaluation = fresh, question = EntityRef<Part>, publishes = Part::EVIDENCE, output = u64, folds(Joined))]
pub struct Links;

#[derive(WorthProducer)]
#[worth(producer = "release.analyze", evaluation = fresh, question = EntityRef<Part>, publishes = Part::EVIDENCE, output = u64, memo(Part::ANALYSIS), reads(Part::ANALYSIS))]
pub struct Analyze;

#[derive(WorthProducer)]
#[worth(producer = "release.case", version = 3, evaluation = fresh, required, reads(Part::DIAMETER, Part::MARGIN, Part::PRIVATE, Part::EXPIRES), case = Basis)]
pub struct ReleaseCaseOf;

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::new(2).unwrap(),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "release.land", writes(Part::RELEASED), quorum = TWO, approves = ReleaseCaseOf)]
pub struct Release {
    pub(super) lot: u64,
}

worth_program! {
    pub struct Plant;
    name: "release", entities: [Part, Station], relations: [Link], folds: [Joined], actions: [Edit, Release], producers: [Analyze, Links],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) type Row = EntityRef<Part>;
pub(super) type User = Session<Plant>;
pub(super) type Plan = ActionPlan<Release>;

pub(super) fn part() -> Part {
    part_until(None)
}

pub(super) fn part_until(until: Option<Timestamp>) -> Part {
    Part {
        until,
        diameter: 10,
        margin: 5,
        color: 0,
        analysis: 7,
        evidence: [0; 32],
        released: false,
        private: 1,
        expires: Timestamp::from_unix_micros(1_000_010),
    }
}

pub(super) fn open(
    disk: &RamDisk,
    clock: Arc<ManualClock>,
    answers: Vec<AnswerRef>,
) -> Home<Plant> {
    Home::<Plant>::builder(RamMedia::new(disk), config_at(clock))
        .approval_case::<Release>(move |reads, id, _| {
            let row = EntityRef::<Part>::new(id)?;
            let mut case = reads.case(Basis {
                diameter: reads
                    .field(row, Part::DIAMETER)?
                    .present()
                    .ok_or(Error::NotFound(id))?,
                acceptable: reads
                    .field(row, Part::MARGIN)?
                    .present()
                    .ok_or(Error::NotFound(id))?
                    > 0,
                private: reads
                    .field(row, Part::PRIVATE)?
                    .present()
                    .ok_or(Error::NotFound(id))?,
                expires: reads
                    .field(row, Part::EXPIRES)?
                    .present()
                    .ok_or(Error::NotFound(id))?,
            });
            for answer in &answers {
                case = case.answer(answer.clone());
            }
            Ok(case)
        })
        .recipe::<Analyze>(|reads, row| {
            let analysis = reads.field(*row, Part::ANALYSIS)?.present();
            Ok(analysis.ok_or(Error::NotFound(row.id()))?)
        })
        .recipe::<Links>(|reads, _| {
            let station = EntityRef::keyed(SCOPE, b"first");
            Ok(match reads.folded::<Joined>(station)? {
                Reduced::Complete(_) => 2,
                Reduced::Undisclosed => 1,
            })
        })
        .open()
        .unwrap()
        .0
}

pub(super) fn edit<T>(
    user: &User,
    write: impl FnMut(&mut Draft<'_, Plant, Edit>) -> Result<T, Error>,
) -> T {
    user.act::<Edit, _>(Run::Fresh, user.principal(), None, write)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Founds the station [`Links`] folds from.
pub(super) fn found_first(draft: &mut Draft<'_, Plant, Edit>) -> Result<(), Error> {
    let station = Station { name: 1 };
    draft
        .in_scope(SCOPE)
        .insert_keyed(b"first", station)
        .map(drop)
}

pub(super) fn ask(user: &User, row: Row) -> AnswerRef {
    recorded::<Analyze>(user, row)
}

pub(super) fn ask_links(user: &User, row: Row) -> AnswerRef {
    recorded::<Links>(user, row)
}

fn recorded<W>(user: &User, row: Row) -> AnswerRef
where
    Plant: Declares<Producer, W>,
    W: WorthRecipe<Question = Row>,
{
    let pin = user.pin().unwrap();
    let (_, line) = on_pin(&pin, |job| job.record_answer_line::<W>(&row)).unwrap();
    publish(user, row, line)
}

fn publish(user: &User, row: Row, line: worth_query_host::AnswerLine) -> AnswerRef {
    edit(user, |draft| {
        draft.set(row, Part::EVIDENCE, line.evidence_stamp())
    });
    user.compute_job(budget(10_000, 1 << 20), CancellationSource::new().token())
        .unwrap()
        .run(|ctx| ctx.snapshot().answer_ref(line, ctx.work()))
        .unwrap()
        .0
}
