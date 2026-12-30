//! What a preview computes is read again once it lands: by the pin that
//! lands it, by the next preview, and after a cold reopen. Every answer is
//! checked against the rows it read, so whatever moved in between runs
//! again, and a preview nobody lands leaves nothing.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::cell::RefCell;
use std::num::NonZeroU8;

use worth_query_decl::{
    worth_program, ApprovalRule, ApprovalTrigger, BranchAuthorization, BranchPolicyDecl, Declares,
    Entity, EntityRef, FieldId, NoRefusal, Producer, QuorumExpr, RebacPolicy, WorthAction,
    WorthBranch, WorthBranchPolicy, WorthProducer, WorthProgram, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, BranchId, CausalBudget, Confined, DerivedCauseTree, Error, Home, HomeConfig,
    ImpactReport, PinnedSnapshot, PreparedPreview, PreviewSnapshot, RamDisk, RamMedia, Reading,
    Run, Session, SnapshotRead, Work, MAIN,
};

use super::fixture::{config, principal, seeded, TurnedDown, OWNER};

mod bounds;
mod disclosure;
mod landing;
mod mismatches;
mod nested;
mod revisions;

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "mill.blank")]
pub struct Blank {
    pub side: i64,
    pub area: i64,
    pub total: i64,
}

/// Shown to whoever may see its blank.
#[derive(WorthSchema)]
#[worth(entity = "mill.chip", disclosed_with = Blank)]
pub struct Chip {
    pub blank: EntityRef<Blank>,
}

#[derive(WorthAction)]
#[worth(action = "mill.cut", writes(Blank, Chip))]
pub struct Cut {}

#[derive(WorthQuery)]
#[worth(query = "mill.sided", from = Blank, public, select(side))]
pub struct Sided {
    #[worth(on = side)]
    pub side: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "mill.area", evaluation = fresh, output = i64, reads(Blank::SIDE))]
pub struct Area;

#[derive(WorthProducer)]
#[worth(producer = "mill.area", version = 2, evaluation = fresh, output = i64, reads(Blank::SIDE))]
pub struct RevisedArea;

#[derive(WorthProducer)]
#[worth(producer = "mill.total", evaluation = fresh, output = i64, reads(Blank::SIDE))]
pub struct Total;

/// A total that may be declined.
#[derive(WorthProducer)]
#[worth(producer = "mill.appraise", evaluation = fresh, output = i64, refusal = TurnedDown, reads(Blank::SIDE))]
pub struct Appraise;

pub struct Reviewed;

impl WorthBranchPolicy for Reviewed {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "mill.reviewed",
        &[],
        &[ApprovalRule::new(
            "mill.review",
            ApprovalTrigger::Always,
            QuorumExpr::AtLeast {
                count: NonZeroU8::MIN,
                ability: Ability::Approve,
                distinct_from_authors: true,
            },
        )],
    );
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Reviewed, forbid_direct_writes)]
pub struct ReviewedMain;

macro_rules! mill {
    ($program:ident, $version:literal, $area:ident $(, $branch:ident: $policy:ident)?) => {
        worth_program! {
            pub struct $program;
            name: "mill.floor", version: $version,
            entities: [Blank, Chip], actions: [Cut], queries: [Sided],
            producers: [$area, Total, Appraise],
            $(branches: [$branch], policies: [$policy],)?
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    };
}

mill!(Mill, 1, Area);
mill!(NextMill, 2, Area);
mill!(RevisedMill, 1, RevisedArea);
mill!(ReviewedMill, 1, Area, ReviewedMain: Reviewed);

type Id = EntityRef<Blank>;

const TOTAL: usize = usize::MAX;
const NONE: [usize; 0] = [];

fn open<P: WorthProgram>(disk: &RamDisk, config: HomeConfig) -> Home<P> {
    Home::<P>::open(RamMedia::new(disk), config).unwrap().0
}

fn session<P: WorthProgram>(home: &Home<P>, name: &str) -> Session<P> {
    home.session(principal(
        home,
        name,
        &[OWNER, &[Ability::Approve]].concat(),
    ))
    .unwrap()
}

fn cut<P: Declares<worth_query_decl::Action, Cut>, T>(
    session: &Session<P>,
    branch: BranchId,
    write: impl FnMut(&mut worth_query_host::Draft<'_, P, Cut>) -> Result<T, Error>,
) -> T {
    session.branches().switch(branch).unwrap();
    let done = session
        .act::<Cut, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed);
    session.branches().switch(MAIN).unwrap();
    done.unwrap().0
}

/// Blanks of side 1, 2 and 3.
fn blanks<P>(session: &Session<P>) -> Vec<Id>
where
    P: Declares<worth_query_decl::Action, Cut> + Declares<Entity, Blank>,
{
    cut(session, MAIN, |d| {
        (1..=3)
            .map(|side| {
                d.insert(Blank {
                    side,
                    area: 0,
                    total: 0,
                })
            })
            .collect()
    })
}

/// Which producers ran, in the order they finished.
#[derive(Default)]
struct Ran(RefCell<Vec<usize>>);

impl Ran {
    fn take(&self) -> Vec<usize> {
        self.0.take()
    }

    fn area<P: Declares<Entity, Blank>>(
        &self,
        reads: &Confined<'_, P>,
        (at, id): (usize, Id),
    ) -> Result<i64, Error> {
        let side = reads.field(id, Blank::SIDE)?.present().unwrap_or(0);
        self.0.borrow_mut().push(at);
        Ok(side * side)
    }

    /// The areas of `ids` summed, each demanded as a child of its own.
    fn total<P, A>(&self, reads: &Confined<'_, P>, ids: &[Id]) -> Result<i64, Error>
    where
        P: Declares<Entity, Blank> + Declares<Producer, A>,
        A: WorthProducer<Output = i64, Refusal = NoRefusal>,
    {
        let mut total = 0;
        for (at, &id) in ids.iter().enumerate() {
            let row = [id.id()];
            total += reads.produce::<A>(of_area(id, &row), |r, _| Ok(self.area(r, (at, id))?))?;
        }
        self.0.borrow_mut().push(TOTAL);
        Ok(total)
    }

    /// The total an unpublished head shows.
    fn previewed<P>(&self, head: &PreviewSnapshot<'_, P>, ids: &[Id]) -> Result<i64, Error>
    where
        P: Declares<Entity, Blank> + Declares<Producer, Area> + Declares<Producer, Total>,
    {
        head.ask_once::<Total>(of_total(ids[0]), |r, _| Ok(self.total::<P, Area>(r, ids)?))
    }

    /// The total `pin` shows, persisted with all it demands.
    fn persisted<P, A>(&self, home: &Home<P>, pin: &PinnedSnapshot<P>, ids: &[Id]) -> i64
    where
        P: Declares<Entity, Blank> + Declares<Producer, A> + Declares<Producer, Total>,
        A: WorthProducer<Output = i64, Refusal = NoRefusal>,
    {
        let total = |r: &Confined<'_, P>, _: &Work| Ok(self.total::<P, A>(r, ids)?);
        home.save::<Total>(pin, of_total(ids[0]), total).unwrap()
    }
}

/// The same total from the producer that may decline it.
fn appraised(ran: &Ran, home: &Home<Mill>, pin: &PinnedSnapshot<Mill>, ids: &[Id]) -> i64 {
    home.persist::<Appraise>(pin, of_total(ids[0]), |r, _| {
        Ok(ran.total::<_, Area>(r, ids)?)
    })
    .unwrap()
}

/// Publishes to the blank's own area.
fn of_area<'a>(id: Id, row: &'a [worth_query_host::EntityId]) -> Reading<'a> {
    Reading::for_rows(b"area", row).publishes(id, Blank::AREA)
}

/// Publishes to the first blank, so its causes can be asked for.
fn of_total(first: Id) -> Reading<'static> {
    Reading::for_rows(b"total", &[]).publishes(first, Blank::TOTAL)
}

/// A home whose main is open, with a branch to land from.
struct World {
    disk: RamDisk,
    home: Home<Mill>,
    maker: Session<Mill>,
    ids: Vec<Id>,
    work: BranchId,
    ran: Ran,
}

impl World {
    fn new() -> Self {
        Self::with(config())
    }

    fn with(config: HomeConfig) -> Self {
        let disk = RamDisk::new();
        let home = open::<Mill>(&disk, config);
        let maker = session(&home, "maker");
        let ids = blanks(&maker);
        let work = maker.branches().create("work").unwrap();
        Self {
            disk,
            home,
            maker,
            ids,
            work,
            ran: Ran::default(),
        }
    }

    /// The total as a reader of the head persists it, with what ran for it.
    fn read(&self) -> (i64, Vec<usize>) {
        let pin = self.maker.pin().unwrap();
        let total = self.ran.persisted::<_, Area>(&self.home, &pin, &self.ids);
        (total, self.ran.take())
    }

    /// The total a merge of the work branch would show, with what ran.
    fn review(&self) -> (i64, Vec<usize>) {
        let review = self.maker.branches().review(self.work).unwrap();
        let total = review.with_candidate(|head| self.ran.previewed(head, &self.ids));
        (total.unwrap(), self.ran.take())
    }

    fn merge(&self) {
        let branches = self.maker.branches();
        branches.merge_branch(self.work, None, None).unwrap();
    }

    fn set(&self, branch: BranchId, at: usize, side: i64) {
        cut(&self.maker, branch, |d| {
            d.set(self.ids[at], Blank::SIDE, side)
        });
    }

    /// The home closed and opened again, with nothing of it in memory.
    fn reopened<P: WorthProgram>(self) -> (Home<P>, Session<P>, Vec<Id>) {
        let who = self.maker.principal();
        drop(self.maker);
        self.home.close().unwrap();
        drop(self.home);
        let home = open::<P>(&self.disk, config());
        let maker = home.session(who).unwrap();
        (home, maker, self.ids)
    }
}

/// Two sides changed on either side of a merge, reviewed and then landed.
fn merged(w: &World) -> (i64, Vec<usize>) {
    w.set(MAIN, 1, 20);
    w.set(w.work, 0, 10);
    let shown = w.review();
    w.merge();
    shown
}
