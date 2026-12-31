//! What a preview computes is read again once it lands: by the pin that
//! lands it, by the next preview, and after a cold reopen. Every answer is
//! checked against the rows it read, so whatever moved in between runs
//! again, and a preview nobody lands leaves nothing.

use crate::suite::one_job::{taken, AskOnce, SaveOnce};
use std::num::NonZeroU8;
use std::sync::{Arc, Mutex, OnceLock};

use worth_query_decl::{
    worth_program, Ability, Answer, ApprovalRule, ApprovalTrigger, BranchAuthorization,
    BranchPolicyDecl, Declares, Entity, EntityId, EntityRef, FieldId, NoRefusal, Producer, Query,
    QuorumExpr, RebacPolicy, Uses, WorthAction, WorthBinaryValue, WorthBranch, WorthBranchPolicy,
    WorthProducer, WorthProgram, WorthQuery, WorthQuestion, WorthRecipe, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, CausalBudget, Confined, Demanded, DerivedCauseTree, Error, Home, HomeBuilder,
    HomeConfig, ImpactReport, PinnedSnapshot, PreparedPreview, PreviewSnapshot, RamDisk, RamMedia,
    Run, Session, SnapshotRead, MAIN,
};

use super::fixture::{answered, config, principal, seeded, TurnedDown, OWNER};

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

/// The area of one blank.
#[derive(WorthProducer)]
#[worth(producer = "mill.area", evaluation = fresh, question = EntityRef<Blank>, output = i64, reads(Blank::SIDE), publishes = Blank::AREA)]
pub struct Area;

#[derive(WorthProducer)]
#[worth(producer = "mill.area", version = 2, evaluation = fresh, question = EntityRef<Blank>, output = i64, reads(Blank::SIDE), publishes = Blank::AREA)]
pub struct RevisedArea;

/// A sum published to the first blank, so its causes can be asked for.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "mill.totalled")]
#[repr(u8)]
pub enum Totalled {
    /// The areas of these, each asked for on its own.
    Areas(Vec<Id>) = 1,
    /// Five, once [`Passes`] declined to speak of the second one.
    Around(Vec<Id>) = 2,
}

impl WorthQuestion for Totalled {
    fn about(&self) -> Option<EntityId> {
        let (Self::Areas(blanks) | Self::Around(blanks)) = self;
        blanks.first().map(|blank| blank.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "mill.total", evaluation = fresh, question = Totalled, output = i64, reads(Blank::SIDE), uses(Area, Passes), publishes = Blank::TOTAL)]
pub struct Total;

#[derive(WorthProducer)]
#[worth(producer = "mill.total", evaluation = fresh, question = Totalled, output = i64, reads(Blank::SIDE), uses(RevisedArea), publishes = Blank::TOTAL)]
pub struct RevisedTotal;

/// The total of some areas, `declined` once it was worked out.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "mill.appraising")]
pub struct Appraising {
    blanks: Vec<Id>,
    declined: bool,
}

impl WorthQuestion for Appraising {
    fn about(&self) -> Option<EntityId> {
        self.blanks.first().map(|blank| blank.id())
    }
}

/// A total that may be declined.
#[derive(WorthProducer)]
#[worth(producer = "mill.appraise", evaluation = fresh, question = Appraising, output = i64, refusal = TurnedDown, reads(Blank::SIDE), uses(Area), publishes = Blank::TOTAL)]
pub struct Appraise;

#[derive(WorthBinaryValue)]
#[worth(namespace = "mill.passing")]
#[repr(u8)]
pub enum Passing {
    /// This total as it is.
    On(Totalled) = 1,
    /// Declines, once it knows the area of this one.
    Declining(Id) = 2,
}
impl WorthQuestion for Passing {}

/// Answers what others publish, and publishes nothing.
#[derive(WorthProducer)]
#[worth(producer = "mill.pass", evaluation = fresh, question = Passing, output = i64, refusal = TurnedDown, reads(Blank::SIDE), uses(Total, Area))]
pub struct Passes;

/// What nobody publishes.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "mill.plain")]
#[repr(u8)]
pub enum Plainly {
    /// The area of a blank. The number tells apart questions of one blank.
    Area(Id, u64) = 1,
    /// The sum of such areas.
    Sum(Vec<Id>) = 2,
    /// How many blanks have this side.
    Sided(i64) = 3,
}
impl WorthQuestion for Plainly {}

#[derive(WorthProducer)]
#[worth(producer = "mill.plain", evaluation = fresh, question = Plainly, output = i64, reads(Blank::SIDE), uses(Plain))]
pub struct Plain;

/// The same from a producer that asks another.
#[derive(WorthProducer)]
#[worth(producer = "mill.apart", evaluation = fresh, question = Plainly, output = i64, reads(Blank::SIDE), uses(Plain))]
pub struct Apart;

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

/// A program of the mill, with the recipes it declares.
trait Floor: WorthProgram + Declares<worth_query_decl::Action, Cut> + Declares<Entity, Blank> {
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self>;
    /// The total `pin` shows, saved with all it asks.
    fn saved(home: &Home<Self>, pin: &PinnedSnapshot<Self>, ids: &[Id]) -> i64;
}

macro_rules! mill {
    ($program:ident, $version:literal $(, $branch:ident: $policy:ident)?) => {
        worth_program! {
            pub struct $program;
            name: "mill.floor", version: $version,
            entities: [Blank, Chip], actions: [Cut], queries: [Sided],
            producers: [Area, Total, Appraise, Passes, Plain, Apart],
            $(branches: [$branch], policies: [$policy],)?
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }

        impl Floor for $program {
            fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
                asked_of_all(home, ran)
            }

            fn saved(home: &Home<Self>, pin: &PinnedSnapshot<Self>, ids: &[Id]) -> i64 {
                home.save::<Total>(pin, Totalled::Areas(ids.to_vec())).unwrap()
            }
        }
    };
}

mill!(Mill, 1);
mill!(NextMill, 2);
mill!(ReviewedMill, 1, ReviewedMain: Reviewed);

fn asked_of_all<P>(home: HomeBuilder<P>, ran: &Ran) -> HomeBuilder<P>
where
    P: WorthProgram,
    P: Declares<Entity, Blank> + Declares<Query, Sided> + Declares<Producer, Area>,
    P: Declares<Producer, Total> + Declares<Producer, Appraise> + Declares<Producer, Passes>,
    P: Declares<Producer, Plain> + Declares<Producer, Apart>,
{
    let [area, total, appraise, plain, apart] = [(); 5].map(|()| ran.clone());
    home.recipe::<Area>(move |c, blank| Ok(area.area(c, *blank)?))
        .recipe::<Total>(move |c, asked| match asked {
            Totalled::Areas(blanks) => total.total::<_, _, Area, _>(c, blanks),
            Totalled::Around(blanks) => {
                let declined = c.ask::<Passes>(&Passing::Declining(blanks[1]))?;
                assert!(matches!(declined, Answer::Declined(_)), "{declined:?}");
                Ok(5)
            }
        })
        .recipe::<Appraise>(move |c, asked| {
            let total = appraise.total::<_, _, Area, _>(c, &asked.blanks)?;
            match asked.declined {
                true => Err(Demanded::Refused(TurnedDown::Because { code: 1 })),
                false => Ok(total),
            }
        })
        .recipe::<Passes>(|c, asked| match asked {
            Passing::On(total) => Ok(answered(c.ask::<Total>(total)?)),
            Passing::Declining(blank) => {
                answered(c.ask::<Area>(blank)?);
                Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
            }
        })
        .recipe::<Plain>(move |c, asked| plain.plainly(c, asked))
        .recipe::<Apart>(move |c, asked| apart.plainly(c, asked))
}

worth_program! {
    pub struct RevisedMill;
    name: "mill.floor", version: 1,
    entities: [Blank, Chip], actions: [Cut], queries: [Sided],
    producers: [RevisedArea, RevisedTotal],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Floor for RevisedMill {
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
        let [area, total] = [(); 2].map(|()| ran.clone());
        home.recipe::<RevisedArea>(move |c, blank| Ok(area.area(c, *blank)?))
            .recipe::<RevisedTotal>(move |c, asked| {
                let (Totalled::Areas(blanks) | Totalled::Around(blanks)) = asked;
                total.total::<_, _, RevisedArea, _>(c, blanks)
            })
    }

    fn saved(home: &Home<Self>, pin: &PinnedSnapshot<Self>, ids: &[Id]) -> i64 {
        let total = Totalled::Areas(ids.to_vec());
        home.save::<RevisedTotal>(pin, total).unwrap()
    }
}

type Id = EntityRef<Blank>;

const TOTAL: usize = usize::MAX;
const NONE: [usize; 0] = [];

fn open<P: Floor>(disk: &RamDisk, config: HomeConfig, ran: &Ran) -> Home<P> {
    let home = Home::builder(RamMedia::new(disk), config);
    P::installed(home, ran).open().unwrap().0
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

/// Which recipes ran in one home, in the order they finished.
#[derive(Clone, Default)]
struct Ran {
    log: Arc<Mutex<Vec<Option<Id>>>>,
    /// The blanks in the order a test counts them.
    ids: Arc<OnceLock<Vec<Id>>>,
}

impl Ran {
    /// The place of each blank whose area was worked out, and [`TOTAL`] for
    /// everything else.
    fn take(&self) -> Vec<usize> {
        let ran = std::mem::take(&mut *self.log.lock().unwrap());
        let ids = self.ids.get().unwrap();
        let place = |id| ids.iter().position(|blank| *blank == id).unwrap();
        ran.into_iter().map(|id| id.map_or(TOTAL, place)).collect()
    }

    fn finished(&self, blank: Option<Id>) {
        self.log.lock().unwrap().push(blank);
    }

    fn area<P: Declares<Entity, Blank>, W>(
        &self,
        c: &Confined<'_, P, W>,
        blank: Id,
    ) -> Result<i64, Error> {
        let side = c.field(blank, Blank::SIDE)?.present().unwrap_or(0);
        self.finished(Some(blank));
        Ok(side * side)
    }

    /// The areas of `blanks` summed, each asked of `A` on its own.
    fn total<P, W, A, R>(&self, c: &Confined<'_, P, W>, blanks: &[Id]) -> Result<i64, Demanded<R>>
    where
        P: WorthProgram + Declares<Producer, A>,
        W: WorthProducer<Refusal = R> + Uses<A>,
        A: WorthRecipe<Question = Id, Output = i64, Refusal = NoRefusal>,
    {
        let mut total = 0;
        for blank in blanks {
            total += answered(c.ask::<A>(blank)?);
        }
        self.finished(None);
        Ok(total)
    }

    fn plainly<P, W>(
        &self,
        c: &Confined<'_, P, W>,
        asked: &Plainly,
    ) -> Result<i64, Demanded<NoRefusal>>
    where
        P: WorthProgram + Declares<Entity, Blank>,
        P: Declares<Query, Sided> + Declares<Producer, Plain>,
        W: WorthProducer<Refusal = NoRefusal> + Uses<Plain>,
    {
        Ok(match asked {
            Plainly::Area(blank, _) => self.area(c, *blank)?,
            Plainly::Sum(blanks) => {
                let mut total = 0;
                for blank in blanks {
                    total += answered(c.ask::<Plain>(&Plainly::Area(*blank, 0))?);
                }
                self.finished(None);
                total
            }
            Plainly::Sided(side) => {
                self.finished(None);
                c.query_all(Sided { side: *side })?.len() as i64
            }
        })
    }
}

/// The total an unpublished head shows.
fn previewed<P: WorthProgram + Declares<Producer, Total>>(
    head: &PreviewSnapshot<'_, P>,
    ids: &[Id],
) -> Result<i64, Error> {
    head.once::<Total>(Totalled::Areas(ids.to_vec()))
}

/// The same total from the producer that may decline it.
fn appraised(home: &Home<Mill>, pin: &PinnedSnapshot<Mill>, ids: &[Id]) -> i64 {
    let asked = Appraising {
        blanks: ids.to_vec(),
        declined: false,
    };
    taken(home.persist::<Appraise>(pin, &asked).unwrap())
}

/// A home whose main is open, with a branch to land from.
struct World<P = Mill> {
    disk: RamDisk,
    home: Home<P>,
    maker: Session<P>,
    ids: Vec<Id>,
    work: BranchId,
    ran: Ran,
}

impl World {
    fn new() -> Self {
        Self::with(config())
    }

    /// The total a merge of the work branch would show, with what ran.
    fn review(&self) -> (i64, Vec<usize>) {
        let review = self.maker.branches().review(self.work).unwrap();
        let total = review.with_candidate(|head| previewed(head, &self.ids));
        (total.unwrap(), self.ran.take())
    }
}

impl<P: Floor> World<P> {
    fn with(config: HomeConfig) -> Self {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = open::<P>(&disk, config, &ran);
        let maker = session(&home, "maker");
        let ids = seeded(&home, || blanks(&maker));
        ran.ids.set(ids.clone()).unwrap();
        let work = maker.branches().create("work").unwrap();
        Self {
            disk,
            home,
            maker,
            ids,
            work,
            ran,
        }
    }

    /// The total as a reader of the head saves it, with what ran for it.
    fn read(&self) -> (i64, Vec<usize>) {
        let total = P::saved(&self.home, &self.maker.pin().unwrap(), &self.ids);
        (total, self.ran.take())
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
    fn reopened<Q: Floor>(self) -> World<Q> {
        let Self {
            disk,
            home,
            maker,
            ids,
            work,
            ..
        } = self;
        let who = maker.principal();
        drop(maker);
        home.close().unwrap();
        drop(home);
        World::found(disk, who, ids, work)
    }

    /// The home on `disk` as `who` finds it.
    fn found(disk: RamDisk, who: EntityId, ids: Vec<Id>, work: BranchId) -> Self {
        let ran = Ran::default();
        ran.ids.set(ids.clone()).unwrap();
        let home = open::<P>(&disk, config(), &ran);
        let maker = home.session(who).unwrap();
        Self {
            disk,
            home,
            maker,
            ids,
            work,
            ran,
        }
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
