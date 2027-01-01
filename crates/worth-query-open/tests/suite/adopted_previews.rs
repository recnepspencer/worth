//! What a preview computes is read again once it lands: by the pin that
//! lands it, by the next preview, and after a cold reopen. Every answer is
//! checked against the rows it read, so whatever moved in between runs
//! again, and a preview nobody lands leaves nothing.

use crate::suite::one_job::{taken, AskOnce, SaveOnce};
use std::num::NonZeroU8;
use std::sync::{Arc, Mutex, OnceLock};

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, Declares, Entity, NoRefusal, Producer, Query,
    WorthBranchPolicy, WorthProducer, WorthQuestion, WorthRecipe,
};
use worth_query_decl::{
    lowering::FieldId, lowering::Uses, worth_program, Ability, Answer, BranchAuthorization,
    EntityId, EntityRef, QuorumExpr, RebacPolicy, WorthAction, WorthBinaryValue, WorthBranch,
    WorthEntity, WorthProgram, WorthQuery,
};
use worth_query_host::{
    BranchId, Confined, Demanded, Error, Home, PinnedSnapshot, PreparedPreview, PreviewSnapshot,
    Session, SnapshotRead, MAIN,
};
use worth_query_open::{HomeBuilder, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{CausalBudget, DerivedCauseTree, ImpactReport};

use super::fixture::{answered, config, principal, seeded, TurnedDown, OWNER};

mod bounds;
mod disclosure;
mod landing;
mod mismatches;
mod nested;
mod revisions;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "mill.blank")]
pub struct Blank {
    pub side: i64,
    pub area: i64,
    pub total: i64,
}

/// Shown to whoever may see its blank.
#[derive(WorthEntity)]
#[worth(name = "mill.chip", disclosed_with = Blank)]
pub struct Chip {
    pub blank: EntityRef<Blank>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "mill.cut_op")]
#[repr(u8)]
pub enum CutOp {
    SeedThreeBlanks = 1,
    SetBlankSide { blank: EntityRef<Blank>, side: i64 } = 2,
    InsertChip { blank: EntityRef<Blank> } = 3,
}

#[derive(WorthAction)]
#[worth(name = "mill.cut", writes(Blank, Chip))]
pub struct Cut {
    pub ops: worth_query_decl::BoundedVec<CutOp, 4096>,
}

impl<P: worth_query_decl::lowering::ProgramScope> worth_query_host::InstalledAction<P> for Cut
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<Entity, Blank>
        + Declares<Entity, Chip>
        + Declares<worth_query_decl::lowering::Action, Self>,
{
    type Made = worth_query_decl::BoundedVec<Id, 65536>;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let rows = (|| -> Result<Vec<Id>, Error> {
            let mut ids = Vec::new();
            for op in input.ops.as_slice().iter().cloned() {
                match op {
                    CutOp::SeedThreeBlanks => {
                        for side in 1..=3 {
                            ids.push(d.insert(Blank {
                                side,
                                area: 0,
                                total: 0,
                            })?);
                        }
                    }
                    CutOp::SetBlankSide { blank, side } => {
                        d.set(blank, Blank::SIDE, side)?;
                    }
                    CutOp::InsertChip { blank } => {
                        d.insert(Chip { blank })?;
                    }
                }
            }
            Ok(ids)
        })()?;
        Ok(worth_query_decl::BoundedVec::new(rows)?)
    }
}

#[derive(WorthQuery)]
#[worth(name = "mill.sided", from = Blank, public, select(side))]
pub struct Sided {
    #[worth(on = side)]
    pub side: i64,
}

/// The area of one blank.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.area", question = EntityRef<Blank>, output = i64, reads(Blank::SIDE), publishes = Blank::AREA)]
pub struct Area;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.area", version = 2, question = EntityRef<Blank>, output = i64, reads(Blank::SIDE), publishes = Blank::AREA)]
pub struct RevisedArea;

/// A sum published to the first blank, so its causes can be asked for.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "mill.totalled")]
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

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.total", question = Totalled, output = i64, reads(Blank::SIDE), uses(Area, Passes), publishes = Blank::TOTAL)]
pub struct Total;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.total", question = Totalled, output = i64, reads(Blank::SIDE), uses(RevisedArea), publishes = Blank::TOTAL)]
pub struct RevisedTotal;

/// The total of some areas, `declined` once it was worked out.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "mill.appraising")]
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
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.appraise", question = Appraising, output = i64, refusal = TurnedDown, reads(Blank::SIDE), uses(Area), publishes = Blank::TOTAL)]
pub struct Appraise;

#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "mill.passing")]
#[repr(u8)]
pub enum Passing {
    /// This total as it is.
    On(Totalled) = 1,
    /// Declines, once it knows the area of this one.
    Declining(Id) = 2,
}

/// Answers what others publish, and publishes nothing.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.pass", question = Passing, output = i64, refusal = TurnedDown, reads(Blank::SIDE), uses(Total, Area))]
pub struct Passes;

/// What nobody publishes.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "mill.plain")]
#[repr(u8)]
pub enum Plainly {
    /// The area of a blank. The number tells apart questions of one blank.
    Area(Id, u64) = 1,
    /// The sum of such areas.
    Sum(Vec<Id>) = 2,
    /// How many blanks have this side.
    Sided(i64) = 3,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.plain", question = Plainly, output = i64, reads(Blank::SIDE), uses(Plain))]
pub struct Plain;

/// The same from a producer that asks another.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mill.apart", question = Plainly, output = i64, reads(Blank::SIDE), uses(Plain))]
pub struct Apart;

pub struct Reviewed;

impl ::worth_query_decl::__macro::WorthDeclaration for Reviewed {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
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
#[worth(name = "main", policy = Reviewed, forbid_direct_writes)]
pub struct ReviewedMain;

/// A program of the mill, with the recipes it declares.
trait Floor:
    WorthProgram
    + Declares<worth_query_decl::lowering::Action, Cut>
    + Declares<Entity, Blank>
    + Declares<Entity, Chip>
where
    Self::Parts: worth_query_open::InstallParts<Self>,
{
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self>;
    /// The total `pin` shows, saved with all it asks.
    fn saved(home: &Home<Self>, pin: &PinnedSnapshot<Self>, ids: &[Id]) -> i64;
}

macro_rules! mill {
    ($program:ident, $version:literal $(, $branch:ident: $policy:ident)?) => {
        worth_program! {
            pub struct $program;
            name: "mill.floor", version: $version,
            declare: [$($policy, $branch,)? Blank, Chip, Cut, Sided, Area, Total, Appraise, Passes, Plain, Apart],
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
    P: WorthProgram
        + Declares<Entity, Blank>
        + Declares<Query, Sided>
        + Declares<Producer, Area>
        + Declares<Producer, Total>
        + Declares<Producer, Appraise>
        + Declares<Producer, Passes>
        + Declares<Producer, Plain>
        + Declares<Producer, Apart>,
{
    let [area, total, appraise, plain, apart] = [(); 5].map(|()| ran.clone());
    home.bind_recipe::<Area>(move |c, blank| Ok(area.area(c, *blank)?))
        .bind_recipe::<Total>(move |c, asked| match asked {
            Totalled::Areas(blanks) => total.total::<_, _, Area, _>(c, blanks),
            Totalled::Around(blanks) => {
                let declined = c.ask::<Passes>(&Passing::Declining(blanks[1]))?;
                assert!(matches!(declined, Answer::Declined(_)), "{declined:?}");
                Ok(5)
            }
        })
        .bind_recipe::<Appraise>(move |c, asked| {
            let total = appraise.total::<_, _, Area, _>(c, &asked.blanks)?;
            match asked.declined {
                true => Err(Demanded::Refused(TurnedDown::Because { code: 1 })),
                false => Ok(total),
            }
        })
        .bind_recipe::<Passes>(|c, asked| match asked {
            Passing::On(total) => Ok(answered(c.ask::<Total>(total)?)),
            Passing::Declining(blank) => {
                answered(c.ask::<Area>(blank)?);
                Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
            }
        })
        .bind_recipe::<Plain>(move |c, asked| plain.plainly(c, asked))
        .bind_recipe::<Apart>(move |c, asked| apart.plainly(c, asked))
}

worth_program! {
    pub struct RevisedMill;
    name: "mill.floor", version: 1,


    declare: [Blank, Chip, Cut, Sided, RevisedArea, RevisedTotal],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Floor for RevisedMill {
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
        let [area, total] = [(); 2].map(|()| ran.clone());
        home.bind_recipe::<RevisedArea>(move |c, blank| Ok(area.area(c, *blank)?))
            .bind_recipe::<RevisedTotal>(move |c, asked| {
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

fn open<P: Floor>(disk: &RamDisk, config: HomeConfig, ran: &Ran) -> Home<P>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    let home = worth_query_open::HomeBuilder::new(RamMedia::new(disk), config);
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

fn cut<
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Action, Cut>
        + Declares<Entity, Blank>
        + Declares<Entity, Chip>,
>(
    session: &Session<P>,
    branch: BranchId,
    ops: Vec<CutOp>,
) -> Vec<Id> {
    session.branches().switch(branch).unwrap();
    let done = session.act(Cut {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    });
    session.branches().switch(MAIN).unwrap();
    done.unwrap().into_iter().collect()
}

/// Blanks of side 1, 2 and 3.
fn blanks<P>(session: &Session<P>) -> Vec<Id>
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Action, Cut>
        + Declares<Entity, Blank>
        + Declares<Entity, Chip>,
{
    cut(session, MAIN, vec![CutOp::SeedThreeBlanks])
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
        P: WorthProgram
            + Declares<Entity, Blank>
            + Declares<Query, Sided>
            + Declares<Producer, Plain>,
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
                c.query_with(Sided { side: *side }, worth_query_host::QueryOptions::All)?
                    .into_rows()
                    .len() as i64
            }
        })
    }
}

mod world;
use world::{appraised, merged, previewed, World};
