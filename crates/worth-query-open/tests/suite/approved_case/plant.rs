//! The action input names the answers. Every home installs the same producer.
use super::super::fixture::{config_at, SCOPE};
use std::{num::NonZeroU8, sync::Arc};
use worth_query_decl::{
    worth_program, Ability, AnswerRef, BranchAuthorization, EntityRef, EvidenceRef, ExactSum,
    FoldLaw, QuorumExpr, RebacPolicy, Reduced, Timestamp, WorthAction, WorthEntity, WorthFold,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Acted, ActionPlan, Draft, Error, Home, Run, Session};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "release.part")]
pub struct Part {
    pub(super) diameter: u64,
    pub(super) margin: u64,
    pub(super) color: u64,
    pub(super) analysis: u64,
    pub(super) released: bool,
    pub(super) private: u64,
    pub(super) expires: Timestamp,
    #[worth(valid_until)]
    until: Option<Timestamp>,
}

#[derive(WorthEntity)]
#[worth(name = "release.case", version = 3)]
pub struct Basis {
    analysis: Option<AnswerRef<Finding>>,
    links: Option<AnswerRef<Connections>>,
    limit: Option<AnswerRef<Finding>>,
    diameter: u64,
    acceptable: bool,
    #[worth(sensitive)]
    private: u64,
    #[worth(valid_until)]
    expires: Timestamp,
}

#[derive(WorthAction)]
#[worth(name = "release.edit", writes(Part, Station, Finding, Connections))]
pub struct Edit {}

#[derive(WorthEntity)]
#[worth(name = "release.station")]
pub struct Station {
    name: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "release.link", from = Station, to = Station, acyclic)]
pub struct Link;

/// The stations joined below one.
#[derive(WorthFold)]
#[worth(name = "release.joined", along = Link, node(Station::NAME), summary = ExactSum<u8>)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Whether links join anything for a part, none of which is of it.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "release.links", question = EntityRef<Part>, output = u64, reads(Part::ANALYSIS), folds(Joined))]
pub struct Links;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "release.analyze", question = EntityRef<Part>, output = u64, memo(Part::ANALYSIS), reads(Part::ANALYSIS))]
pub struct Analyze;

#[derive(WorthEntity)]
#[worth(name = "release.finding", answers = Analyze)]
pub struct Finding {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Analyze>,
    #[worth(answer = person)]
    pub result: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "release.connections", answers = Links)]
pub struct Connections {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Links>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "release.case", version = 3, reads(Finding::PART, Connections::PART, Part::DIAMETER, Part::MARGIN, Part::PRIVATE, Part::EXPIRES), subject = Part, output = Basis)]
pub struct ReleaseCaseOf;

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::new(2).unwrap(),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(Clone, Copy, Default, WorthAction)]
#[worth(name = "release.land", writes(Part::RELEASED, Part::ANALYSIS), quorum = TWO, approves = ReleaseCaseOf)]
pub struct Release {
    pub(super) lot: u64,
    pub(super) analysis: Option<EntityRef<Finding>>,
    pub(super) links: Option<EntityRef<Connections>>,
    pub(super) limit: Option<AnswerRef<Finding>>,
}

worth_program! {
    pub struct Plant;
    name: "release", entities: [Part, Station, Finding, Connections], relations: [Link], folds: [Joined], actions: [Edit, Release], recipes: [Analyze, Links],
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
        released: false,
        private: 1,
        expires: Timestamp::from_unix_micros(1_000_010),
    }
}

pub(super) fn open(disk: &RamDisk, clock: Arc<ManualClock>) -> Home<Plant> {
    worth_query_open::HomeBuilder::<Plant>::new(RamMedia::new(disk), config_at(clock))
        .bind_answer_check::<Finding>(|_, _, _, _| Ok(()))
        .bind_case::<Release>(|reads, id, input| {
            let row = EntityRef::<Part>::new(id)?;
            Ok(reads.case(Basis {
                analysis: input
                    .analysis
                    .map(|row| reads.answer_ref(row))
                    .transpose()?,
                links: input.links.map(|row| reads.answer_ref(row)).transpose()?,
                // A citation received on the wire owes the same walk.
                limit: input.limit,
                diameter: reads
                    .field(row, Part::DIAMETER)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(id))?,
                acceptable: reads
                    .field(row, Part::MARGIN)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(id))?
                    > 0,
                private: reads
                    .field(row, Part::PRIVATE)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(id))?,
                expires: reads
                    .field(row, Part::EXPIRES)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(id))?,
            }))
        })
        .bind_recipe::<Analyze>(|reads, row| {
            let analysis = reads.field(*row, Part::ANALYSIS)?.present();
            Ok(analysis.ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?)
        })
        .bind_recipe::<Links>(|reads, _| {
            let station = EntityRef::keyed(SCOPE, b"first");
            Ok(match reads.fold::<Joined>(station)? {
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
    mut write: impl FnMut(&mut Draft<'_, Plant, Edit>) -> Result<T, Error>,
) -> T {
    user.act(Run::fresh(user.principal(), Edit {}), |draft, _| {
        write(draft)
    })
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

pub(super) fn ask(user: &User, row: Row) -> EntityRef<Finding> {
    let answer = user
        .act(Run::fresh(row, Edit {}), |d, _| {
            Ok(d.request_answer::<Finding>(row)?.row())
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    supply(user, row, answer, 7);
    answer
}

pub(super) fn supply(user: &User, row: Row, answer: EntityRef<Finding>, value: u64) {
    user.act(Run::fresh(row, Edit {}), |d, _| d.answer(answer, value))
        .and_then(Acted::executed)
        .unwrap();
}

pub(super) fn ask_links(user: &User, row: Row) -> EntityRef<Connections> {
    user.act(Run::fresh(row, Edit {}), |d, _| {
        Ok(d.request_answer::<Connections>(row)?.row())
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}
