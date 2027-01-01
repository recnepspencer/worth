//! Blocks closer than the declared clearance settle a row apiece, whoever
//! owns them. A test's own loop over every two blocks says which rows those
//! are; the callbacks record exactly which pairs they were handed.

mod boundaries;
mod branches;
mod deletion;
mod details;
mod hidden;
mod inserts;
mod memoized;
mod other_declarations;
mod receipts;
mod reopened;
mod selection;
mod work;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{Draft, Error, GrantTarget, Home, ReadHead, Reads, Session, MAIN};
use worth_query_host::{Gap, SettledPage};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use super::{APART, DENIED, OWNERS};
use crate::suite::fixture::{config, entrant, grant, OWNER};

/// What the clearance is settled with, in the unit of the boxes.
const PAD: f64 = 0.5;

#[derive(WorthEntity)]
#[worth(name = "floor.block")]
pub struct Block {
    pub area: SpatialBox<3>,
    /// Below zero no pair of it can be decided.
    pub load: i64,
    /// Below zero no pair of it can be priced.
    #[worth(sensitive)]
    pub cost: i64,
    /// The block's own output, which no pair reads.
    #[worth(derived = "load * 10")]
    pub thrust: i64,
}

/// A supplier's recipe, of which only the weight is released.
#[derive(WorthEntity)]
#[worth(name = "floor.recipe")]
pub struct Recipe {
    #[worth(public_projection)]
    pub weight: i64,
    pub steps: i64,
}

#[derive(WorthRelation)]
#[worth(name = "floor.made_by", from = Block, to = Recipe, max_out = 1, cross_context)]
pub struct MadeBy {}

#[derive(WorthIndex)]
#[worth(name = "floor.areas", on = Block, spatial(area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(name = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Block>,
    pub right: EntityRef<Block>,
    pub load: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, Unpriced>,
}

/// The open load may be read again beside the cost it does not disclose.
#[worth_query_decl::settle_inputs(reads(Block::COST, Block::LOAD))]
pub struct FindNearDetail;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "floor.unpriced")]
pub enum Unpriced {
    #[worth(say = "no price")]
    NoPrice,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "floor.unloaded")]
pub enum Unloaded {
    #[worth(say = "no load")]
    NoLoad,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "floor.find_near", refusal = Unloaded, left = Areas, right = Areas, row = Near, pad = 0.5,
    reads(Block::LOAD, Block::AREA), detail = FindNearDetail, linked(MadeBy, Recipe::WEIGHT)
)]
pub struct FindNear;

/// The same field declaration is usable in both roles. Only the ordinary
/// helper can also check presence.
#[test]
fn ordinary_and_witnessed_fields_have_their_declared_operations() {
    use worth_query_open::ProducerReads;
    fn lawful(
        ordinary: &mut ProducerReads<'_, FindNearDetail>,
        pair: &mut ProducerReads<'_, FindNear>,
        detail: &mut ProducerReads<'_, <FindNear as WorthPairProducer>::Detail>,
        block: EntityRef<Block>,
    ) {
        let _ = ordinary.exists(block);
        let _ = ordinary.read_field(block, Block::COST);
        let _ = pair.read_field(block, Block::LOAD);
        let _ = detail.read_field(block, Block::COST);
    }
    let _ = lawful;
}

/// Which pages of near blocks to add up.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "floor.finding")]
pub struct Finding {
    /// The block the pairs are of, or the box they are in.
    of: Option<EntityRef<Block>>,
    within: SpatialBox<3>,
    /// The clearance, or what the pairs were settled with.
    clearance: Option<CanonicalF64>,
    /// A block near no other, and how many of its pages are read first.
    empty: Option<EntityRef<Block>>,
    pages: u32,
}

impl WorthQuestion for Finding {}

impl Finding {
    fn of(block: EntityRef<Block>, clearance: Option<f64>) -> Self {
        Self {
            of: Some(block),
            clearance: clearance.map(canonical),
            ..Self::within(cube([0.0; 3], 0.0), 0.0)
        }
    }

    fn within(area: SpatialBox<3>, clearance: f64) -> Self {
        Self {
            of: None,
            within: area,
            clearance: Some(canonical(clearance)),
            empty: None,
            pages: 0,
        }
    }
}

/// Ten for each pair found, and one for each gap.
#[worth_query_decl::question(name = "floor.found",  question = Finding, output = u64,)]
pub struct Found;

#[derive(Clone, Default)]
pub struct FloorHooks {
    pub runs: Arc<std::sync::atomic::AtomicUsize>,
    pub before_write: Arc<Mutex<Option<Box<dyn FnMut() + Send>>>>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "floor.op")]
#[repr(u8)]
pub enum FloorOp {
    InsertBlock {
        scope_raw: Option<u64>,
        area: SpatialBox<3>,
        load: i64,
        cost: i64,
        run_hook: bool,
    } = 1,
    SetArea {
        block: EntityRef<Block>,
        area: SpatialBox<3>,
    } = 2,
    SetLoad {
        block: EntityRef<Block>,
        load: i64,
    } = 3,
    SetCost {
        block: EntityRef<Block>,
        cost: i64,
    } = 4,
    DeleteBlock {
        block: EntityRef<Block>,
    } = 5,
    MoveBlockScope {
        block: EntityRef<Block>,
        scope_raw: u64,
    } = 6,
    InsertLinkedRecipe {
        scope_raw: u64,
        weight: i64,
        steps: i64,
        block: EntityRef<Block>,
    } = 7,
    SetRecipeSteps {
        recipe: EntityRef<Recipe>,
        steps: i64,
    } = 8,
    SetRecipeWeight {
        recipe: EntityRef<Recipe>,
        weight: i64,
    } = 9,
    BumpBlockLoad {
        block: EntityRef<Block>,
        run_hook: bool,
    } = 10,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.floor_out",version=1,life=owner)]
pub struct FloorOut {
    pub blocks: worth_query_decl::BoundedVec<EntityRef<Block>, 4096>,
    pub recipes: worth_query_decl::BoundedVec<EntityRef<Recipe>, 4096>,
}

pub type Edit = EditFloor;
#[worth_query_host::action(
    name = "floor.edit",
    writes(Block, Recipe, MadeBy),
    with = FloorHooks
)]
pub fn edit_floor(
    d: &mut Draft<'_, Floor, Edit>,
    hooks: &FloorHooks,
    ops: worth_query_decl::BoundedVec<FloorOp, 4096>,
) -> Result<FloorOut, Error> {
    let mut out = FloorOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            FloorOp::InsertBlock {
                scope_raw,
                area,
                load,
                cost,
                run_hook,
            } => {
                if run_hook {
                    hooks.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let mut hook = hooks.before_write.lock().unwrap().take();
                    if let Some(ref mut f) = hook {
                        f();
                    }
                }
                let row = Block {
                    area,
                    load,
                    cost,
                    thrust: 0,
                };
                let id = match scope_raw {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(row)?,
                    None => d.insert(row)?,
                };
                out.blocks.try_push(id)?;
            }
            FloorOp::SetArea { block, area } => d.set(block, Block::AREA, area)?,
            FloorOp::SetLoad { block, load } => d.set(block, Block::LOAD, load)?,
            FloorOp::SetCost { block, cost } => d.set(block, Block::COST, cost)?,
            FloorOp::DeleteBlock { block } => d.delete(block)?,
            FloorOp::MoveBlockScope { block, scope_raw } => {
                d.move_scope(block, ScopeKey::__from_raw_storage(scope_raw))?
            }
            FloorOp::InsertLinkedRecipe {
                scope_raw,
                weight,
                steps,
                block,
            } => {
                let recipe = d
                    .in_scope(ScopeKey::__from_raw_storage(scope_raw))
                    .insert(Recipe { weight, steps })?;
                d.relate::<MadeBy>(block, recipe)?;
                out.recipes.try_push(recipe)?;
            }
            FloorOp::SetRecipeSteps { recipe, steps } => d.set(recipe, Recipe::STEPS, steps)?,
            FloorOp::SetRecipeWeight { recipe, weight } => d.set(recipe, Recipe::WEIGHT, weight)?,
            FloorOp::BumpBlockLoad { block, run_hook } => {
                if run_hook {
                    hooks.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let mut hook = hooks.before_write.lock().unwrap().take();
                    if let Some(ref mut f) = hook {
                        f();
                    }
                }
                let load = d.read_field(block, Block::LOAD)?.unwrap();
                d.set(block, Block::LOAD, load + 1)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Floor;
    name: "floor.program",


    declare: [FindNear, Areas, Block, Recipe, Near, Edit, Found, MadeBy],
    resources: [FloorHooks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Pair = (EntityId, EntityId);

fn canonical(number: f64) -> CanonicalF64 {
    CanonicalF64::from_f64(number).unwrap()
}

fn found(c: &Reads<'_, Floor, Found>, asked: &Finding) -> Result<u64, Error> {
    if let Some(block) = asked.empty {
        for page in 0..asked.pages {
            let clearance = f64::from(page) * f64::EPSILON;
            let (rows, _) = c
                .pairs::<FindNear>(worth_query_host::PairQuery::Within {
                    end: block,
                    clearance,
                })?
                .into_parts();
            assert!(rows.is_empty());
        }
    }
    let clearance = asked.clearance.map(CanonicalF64::to_f64);
    let page = match (asked.of, clearance) {
        (Some(block), None) => c.pairs::<FindNear>(worth_query_host::PairQuery::Left(block))?,
        (Some(block), Some(clearance)) => {
            c.pairs::<FindNear>(worth_query_host::PairQuery::Within {
                end: block,
                clearance,
            })?
        }
        (None, clearance) => c.pairs::<FindNear>(worth_query_host::PairQuery::Window {
            probe: asked.within,
            clearance: clearance.unwrap_or(PAD),
        })?,
    };
    let (rows, gaps) = page.into_parts();
    Ok(rows.len() as u64 * 10 + gaps.len() as u64)
}

/// The pairs each callback was handed, in order.
#[derive(Clone, Default)]
struct Runs {
    captured: Arc<std::sync::OnceLock<(bool, std::sync::Weak<ReadHead<Floor>>)>>,
    decided: Arc<Mutex<Vec<Pair>>>,
    priced: Arc<Mutex<Vec<Pair>>>,
    /// Makes the next pair decided say so, then wait to go on.
    pause: Arc<Mutex<Option<(Sender<()>, Receiver<()>)>>>,
}

impl Runs {
    fn take(&self) -> (Vec<Pair>, Vec<Pair>) {
        [&self.decided, &self.priced]
            .map(|runs| {
                let mut runs = std::mem::take(&mut *runs.lock().unwrap());
                runs.sort_unstable();
                runs
            })
            .into()
    }
}

fn open(disk: &RamDisk, runs: &Runs, hooks: &FloorHooks, config: HomeConfig) -> Home<Floor> {
    let (decided, priced) = (runs.decided.clone(), runs.priced.clone());
    let pause = runs.pause.clone();
    let decision = runs.captured.clone();
    let detail = runs.captured.clone();
    worth_query_open::HomeBuilder::<Floor>::new(RamMedia::new(disk), config)
        .provide(hooks.clone())
        .bind_pair_producer::<FindNear>(
            move |reads, left, right| {
                if let Some((false, pin)) = decision.get()
                    && let Some(pin) = pin.upgrade()
                {
                    let _ = pin.view(left);
                }
                let paused = pause.lock().unwrap().take();
                if let Some((reached, go_on)) = paused {
                    reached.send(()).unwrap();
                    go_on.recv().unwrap();
                }
                decided.lock().unwrap().push((left.id(), right.id()));
                let mut load = 0;
                for block in [left, right] {
                    reads.read_field(block, Block::AREA)?;
                    let own = reads.read_field(block, Block::LOAD)?;
                    if own < 0 {
                        return Err(Unloaded::NoLoad.into());
                    }
                    let weight = reads.linked_field::<MadeBy, _, _>(block, Recipe::WEIGHT)?;
                    load += own + weight.unwrap_or(0);
                }
                Ok(Some(NearOpen { load }))
            },
            Box::new(move |reads, left, right, open| {
                if let Some((true, pin)) = detail.get()
                    && let Some(pin) = pin.upgrade()
                {
                    let _ = pin.view(left);
                }
                priced.lock().unwrap().push((left.id(), right.id()));
                let cost = [
                    reads.read_field(left, Block::COST)?,
                    reads.read_field(right, Block::COST)?,
                ];
                if cost.iter().any(|cost| *cost < 0) {
                    return Err(Unpriced::NoPrice.into());
                }
                Ok(cost.iter().sum::<i64>() * open.load)
            }),
        )
        .bind_recipe::<Found>(|c, asked| Ok(found(c, asked)?))
        .open()
        .unwrap()
        .0
}

pub(in crate::suite) struct Shop {
    home: Home<Floor>,
    pub(in crate::suite) author: Session<Floor>,
    runs: Runs,
    hooks: FloorHooks,
}

impl Shop {
    pub(in crate::suite) fn new() -> Self {
        Self::on(&RamDisk::new())
    }

    fn on(disk: &RamDisk) -> Self {
        Self::under(disk, config())
    }

    /// Opens or reopens the shop on `disk`, its author owning every scope.
    fn under(disk: &RamDisk, config: HomeConfig) -> Self {
        let runs = Runs::default();
        let hooks = FloorHooks::default();
        let home = open(disk, &runs, &hooks, config);
        let author = entrant(&home, "author");
        grant(&home, ("on main", author), OWNER, GrantTarget::Branch(MAIN));
        for scope in OWNERS.into_iter().chain([APART, DENIED]) {
            let label = format!("author in {}", scope.get());
            grant(&home, (&label, author), OWNER, GrantTarget::Scope(scope));
        }
        let author = home.session(author).unwrap();
        Self {
            home,
            author,
            runs,
            hooks,
        }
    }

    /// A reader of `scopes` holding `abilities` there.
    fn reader(&self, name: &str, abilities: &[Ability], scopes: &[ScopeKey]) -> Session<Floor> {
        let who = entrant(&self.home, name);
        for scope in scopes {
            let label = format!("{name} in {}", scope.get());
            grant(
                &self.home,
                (&label, who),
                abilities,
                GrantTarget::Scope(*scope),
            );
        }
        self.home.session(who).unwrap()
    }

    pub(in crate::suite) fn insert(
        &self,
        blocks: &[(ScopeKey, SpatialBox<3>)],
    ) -> Vec<EntityRef<Block>> {
        let ops = blocks
            .iter()
            .map(|&(scope, area)| FloorOp::InsertBlock {
                scope_raw: Some(scope.get()),
                area,
                load: 1,
                cost: 2,
                run_hook: false,
            })
            .collect();
        edit(&self.author, ops).blocks.into_iter().collect()
    }

    pub(in crate::suite) fn place(&self, block: EntityRef<Block>, area: SpatialBox<3>) {
        edit(&self.author, vec![FloorOp::SetArea { block, area }]);
    }
}

fn edit(session: &Session<Floor>, ops: Vec<FloorOp>) -> FloorOut {
    let acted = session.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    });
    acted.unwrap()
}

pub(in crate::suite) fn cube(at: [f64; 3], side: f64) -> SpatialBox<3> {
    SpatialBox::new(at, at.map(|min| min + side)).unwrap()
}

/// What a page shows: rows by their ends, with the price as disclosed.
type Shown = (BTreeMap<Pair, (EntityId, i64, String)>, Vec<Gap>);

fn shown(page: SettledPage<Near>) -> Shown {
    let (rows, gaps) = page.into_parts();
    let rows = rows.iter().map(|(id, row)| {
        let left = row.value(Near::LEFT).unwrap().present().unwrap().id();
        let right = row.value(Near::RIGHT).unwrap().present().unwrap().id();
        let load = row.value(Near::LOAD).unwrap().present().unwrap();
        let price = format!("{:?}", row.value(Near::PRICE));
        ((left, right), (id.id(), load, price))
    });
    (rows.collect(), gaps)
}

fn near(pin: &ReadHead<Floor>, block: EntityRef<Block>) -> Shown {
    shown(
        pin.pairs::<FindNear>(worth_query_host::PairQuery::Left(block))
            .unwrap(),
    )
}

/// Every pair of `blocks` a reader is shown, each from both of its ends.
fn all_near(session: &Session<Floor>, blocks: &[EntityRef<Block>]) -> BTreeSet<Pair> {
    let pin = session.pin().unwrap();
    let mut seen = BTreeMap::new();
    for &block in blocks {
        let (rows, gaps) = near(&pin, block);
        assert_eq!(gaps, []);
        for pair in rows.into_keys() {
            assert!(pair.0 < pair.1 && [pair.0, pair.1].contains(&block.id()));
            *seen.entry(pair).or_insert(0) += 1;
        }
    }
    assert!(
        seen.values().all(|times| *times == 2),
        "one end lacks a row"
    );
    seen.into_keys().collect()
}

use clearance::expected;
/// Whole-numbered boxes scattered so that some meet and most do not.
struct Scatter(u64);

impl Scatter {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }

    fn cube(&mut self) -> SpatialBox<3> {
        let at = [0; 3].map(|_: u8| self.below(12) as f64);
        cube(at, (1 + self.below(3)) as f64)
    }
}

mod clearance;

#[test]
fn pair_decision_and_detail_refuse_outer_pins() {
    for detail in [false, true] {
        let shop = Shop::new();
        let area = cube([0.; 3], 2.);
        let blocks = shop.insert(&[(OWNERS[0], area), (OWNERS[1], cube([8.; 3], 2.))]);
        let pin = Arc::new(shop.author.pin().unwrap());
        assert!(shop
            .runs
            .captured
            .set((detail, Arc::downgrade(&pin)))
            .is_ok());
        let op = FloorOp::SetArea {
            block: blocks[1],
            area,
        };
        let result = shop.author.act(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        });
        let refused = result.err().map(Error::from).unwrap();
        assert!(refused.is_release_unavailable(), "{refused:?}");
        assert_eq!(shop.author.pin().unwrap().commit(), pin.commit());
        drop(pin);
        shop.place(blocks[1], area);
    }
}
