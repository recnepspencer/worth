//! A host-bound rule is decided by the closure its home binds, never by
//! the program alone: two homes of one program keep their own limits side
//! by side, and a refusal reads exactly as a declared rule's does.

mod admission;
mod read_faults;
mod recovery;
mod swallowed_stops;
mod transitions;

use std::sync::Arc;

use worth_query_decl::lowering::{
    Action, ChangedKey, Declares, Entity, RuleChanges, RuleDecl, Watch, WorthBoundChangeRule,
    WorthBoundInvariant, WorthInvariant, WorthRule,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeRows, Violation,
    WorthAction, WorthBinaryValue, WorthEntity, WorthProgram,
};
use worth_query_host::{CommitId, Draft, Error, Home, InstalledAction, Session};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, principal, refused_by, HOME, OWNER};

#[derive(WorthEntity)]
#[worth(name = "lot.lot")]
pub struct Lot {
    pub code: i64,
}

#[derive(WorthEntity)]
#[worth(name = "lot.item", owned_by = Lot, key = slot)]
pub struct Item {
    pub slot: u16,
    pub kind: i64,
    pub weight: i64,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "lot.stock_op")]
#[repr(u8)]
pub enum StockOp {
    InsertLot {
        code: i64,
    } = 1,
    InsertItem {
        lot: EntityRef<Lot>,
        slot: u16,
        kind: i64,
        weight: i64,
    } = 2,
    SetItemWeight {
        item: EntityRef<Item>,
        weight: i64,
    } = 3,
    DeleteItem {
        item: EntityRef<Item>,
    } = 4,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.stock_out",version=1,life=owner)]
pub struct StockOut {
    pub lots: worth_query_decl::BoundedVec<EntityRef<Lot>, 4096>,
    pub items: worth_query_decl::BoundedVec<EntityRef<Item>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "lot.stock", writes(Lot, Item))]
pub struct Stock {
    pub op: StockOp,
}

impl<P: worth_query_decl::lowering::ProgramScope> InstalledAction<P> for Stock
where
    P: Declares<Entity, Lot> + Declares<Entity, Item>,
{
    type Made = StockOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = StockOut::default();
        match input.op {
            StockOp::InsertLot { code } => out.lots.try_push(d.insert(Lot { code })?)?,
            StockOp::InsertItem {
                lot,
                slot,
                kind,
                weight,
            } => out
                .items
                .try_push(d.insert_owned(lot, Item { slot, kind, weight })?)?,
            StockOp::SetItemWeight { item, weight } => d.set(item, Item::WEIGHT, weight)?,
            StockOp::DeleteItem { item } => d.delete(item)?,
        }
        Ok(out)
    }
}

pub const KINDS: &str = "lot.kinds";
pub const LOAD: &str = "lot.load";
pub const FOREIGN: &str = "item kind not stocked here";
pub const HEAVY: &str = "lot over its load (witnesses: lot.item.weight)";

/// Every item is of a kind its home stocks.
pub struct Kinds;

impl WorthBoundChangeRule for Kinds {
    const NAME: &'static str = KINDS;
    const WATCH: &'static [Watch] = &[Watch::rows::<Item>()];
}

impl ::worth_query_decl::__macro::WorthDeclaration for Kinds {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Kinds {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Kinds>();
}

/// The items of one lot weigh at most the load its home allows.
pub struct Load;

impl WorthBoundInvariant for Load {
    const NAME: &'static str = LOAD;
    type Entity = Item;

    fn prepare_scope(changed: ChangedKey<'_, Item>) -> Scope<Item> {
        Scope::children_of(changed.parent())
    }
}

impl ::worth_query_decl::__macro::WorthDeclaration for Load {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Load {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Load>();
}

worth_program! {
    pub struct Lots;
    name: "lot.program",
    version: 1,


    declare: [Kinds, Load, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What one home stocks and carries.
pub struct Limits {
    pub kinds: &'static [i64],
    pub load: i64,
}

pub const KIND_A: i64 = 1;
pub const KIND_B: i64 = 2;
pub const STRICT: Limits = Limits {
    kinds: &[KIND_A],
    load: 100,
};
pub const LENIENT: Limits = Limits {
    kinds: &[KIND_A, KIND_B],
    load: 1000,
};

fn stocked(limits: &Limits, changes: &RuleChanges<'_>) -> Result<(), Violation> {
    for delta in changes.changed::<Item>()? {
        if delta
            .after
            .is_some_and(|item| !limits.kinds.contains(&item.kind))
        {
            return Err(Violation::new(FOREIGN));
        }
    }
    Ok(())
}

fn carried(limits: &Limits, rows: ScopeRows<'_, Item>) -> Result<(), Violation> {
    let mut weight = 0;
    for row in rows.iter() {
        weight += row.get(Item::WEIGHT)?;
    }
    match weight > limits.load {
        true => Err(Violation::new("lot over its load").witness(Item::WEIGHT)),
        false => Ok(()),
    }
}

/// `builder` with both rules bound to `limits`.
pub fn bound(builder: HomeBuilder<Lots>, limits: Limits) -> HomeBuilder<Lots> {
    let kinds = Arc::new(limits);
    let loads = Arc::clone(&kinds);
    builder
        .bind_changes::<Kinds>(move |changes| stocked(&kinds, changes))
        .bind_invariant::<Load>(move |_, rows| carried(&loads, rows))
}

pub fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

/// A stocker's session on a fresh `disk`, opened with both rules bound
/// to `limits`.
pub fn open(disk: &RamDisk, limits: Limits) -> (Home<Lots>, Session<Lots>) {
    let home = opened(disk, limits).unwrap();
    let session = home.session(principal(&home, "stocker", OWNER)).unwrap();
    (home, session)
}

/// The stocker's session on `disk` reopened cold, with both rules bound to
/// `limits`.
pub fn reopen(disk: &RamDisk, limits: Limits) -> (Home<Lots>, Session<Lots>) {
    let home = opened(disk, limits).unwrap();
    let (who, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"stocker")
        .unwrap();
    let session = home.session(who).unwrap();
    (home, session)
}

fn opened(disk: &RamDisk, limits: Limits) -> Result<Home<Lots>, Error> {
    bound(
        worth_query_open::HomeBuilder::new(RamMedia::new(disk), config()),
        limits,
    )
    .open()
    .map(|(home, _)| home)
}

/// Runs `op` as one stocking commit on the session's branch.
pub fn stock<P>(session: &Session<P>, op: StockOp) -> Result<(StockOut, CommitId), Error>
where
    P: WorthProgram + Declares<Action, Stock> + Declares<Entity, Lot> + Declares<Entity, Item>,
{
    session
        .observe_publication(|session| {
            session
                .act(Stock { op })
                .map_err(worth_query_host::Error::from)
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .map(|(value, committed)| (value, committed.commit().unwrap()))
}

pub fn lot<P>(session: &Session<P>) -> EntityRef<Lot>
where
    P: WorthProgram + Declares<Action, Stock> + Declares<Entity, Lot> + Declares<Entity, Item>,
{
    stock(session, StockOp::InsertLot { code: 7 })
        .unwrap()
        .0
        .lots[0]
}

pub fn item(slot: u16, kind: i64, weight: i64) -> Item {
    Item { slot, kind, weight }
}

/// Stocks `item` in `lot`.
pub fn put<P>(
    session: &Session<P>,
    lot: EntityRef<Lot>,
    item: Item,
) -> Result<(EntityRef<Item>, CommitId), Error>
where
    P: WorthProgram + Declares<Action, Stock> + Declares<Entity, Lot> + Declares<Entity, Item>,
{
    let Item { slot, kind, weight } = item;
    let (out, commit) = stock(
        session,
        StockOp::InsertItem {
            lot,
            slot,
            kind,
            weight,
        },
    )?;
    Ok((out.items[0], commit))
}

pub fn foreign<T: std::fmt::Debug>(outcome: Result<T, Error>) {
    refused_by(outcome, KINDS, FOREIGN);
}

pub fn heavy<T: std::fmt::Debug>(outcome: Result<T, Error>) {
    refused_by(outcome, LOAD, HEAVY);
}

pub const MISSING: &str = "is host-bound and its home binds no closure to it";
pub const TWICE: &str = "is bound twice on one home";
pub const STRAY: &str = "is bound but the program declares no such rule";
pub const OTHER: &str = "is bound by a closure made for another declaration";

/// Whether `outcome` is `rule`'s binding refusing for `reason`.
pub fn unbound<T>(outcome: Result<T, Error>, rule: &str, reason: &str) {
    match outcome.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Declaration(refused)) => {
            let worth_query_decl::Error::RuleBinding {
                rule: by,
                reason: why,
            } = *refused
            else {
                panic!("expected `{rule}`'s binding to refuse, got {refused}")
            };
            assert_eq!((by, why), (rule, reason));
        }
        Err(other) => panic!("expected `{rule}`'s binding to refuse, got {other:?}"),
        Ok(_) => panic!("expected `{rule}`'s binding to refuse"),
    }
}

#[test]
fn two_homes_of_one_program_each_decide_by_their_own_closures() {
    let (strict_disk, lenient_disk) = (RamDisk::new(), RamDisk::new());
    let (_strict_home, strict) = open(&strict_disk, STRICT);
    let (_lenient_home, lenient) = open(&lenient_disk, LENIENT);
    let (in_strict, in_lenient) = (lot(&strict), lot(&lenient));
    let (strict, lenient) = (&strict, &lenient);
    std::thread::scope(|threads| {
        for round in 0..4 {
            let slot = 10 * round;
            threads.spawn(move || {
                foreign(put(strict, in_strict, item(slot + 1, KIND_B, 1)));
                put(lenient, in_lenient, item(slot + 1, KIND_B, 1)).unwrap();
            });
            threads.spawn(move || {
                put(lenient, in_lenient, item(slot + 2, KIND_A, 200)).unwrap();
                heavy(put(strict, in_strict, item(slot + 2, KIND_A, 200)));
            });
        }
    });
    put(strict, in_strict, item(90, KIND_A, 100)).unwrap();
    heavy(put(strict, in_strict, item(91, KIND_A, 1)));
    put(lenient, in_lenient, item(91, KIND_A, 1)).unwrap();
}

/// The declared twins of [`Kinds`] and [`Load`], deciding by [`STRICT`].
pub struct DeclaredKinds;

impl ::worth_query_decl::__macro::WorthDeclaration for DeclaredKinds {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for DeclaredKinds {
    const RULE: RuleDecl = RuleDecl::changes(KINDS, &[Watch::rows::<Item>()], &[], |changes| {
        stocked(&STRICT, changes)
    });
}

pub struct DeclaredLoad;

impl ::worth_query_decl::__macro::WorthDeclaration for DeclaredLoad {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for DeclaredLoad {
    const NAME: &'static str = LOAD;
    type Entity = Item;

    fn prepare_scope(changed: ChangedKey<'_, Item>) -> Scope<Item> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Item>, rows: ScopeRows<'_, Item>) -> Result<(), Violation> {
        carried(&STRICT, rows)
    }
}

worth_program! {
    pub struct DeclaredLots;
    name: "lot.program",
    version: 1,


    declare: [DeclaredKinds, DeclaredLoad, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The outcomes of stocking one foreign item, then two items past the
/// load, on a fresh `session`.
fn outcomes<P>(session: &Session<P>) -> Vec<Result<(), Error>>
where
    P: WorthProgram + Declares<Action, Stock> + Declares<Entity, Lot> + Declares<Entity, Item>,
{
    let lot = lot(session);
    [item(1, KIND_B, 1), item(2, KIND_A, 73), item(3, KIND_A, 41)]
        .into_iter()
        .map(|item| put(session, lot, item).map(drop))
        .collect()
}

#[test]
fn a_bound_refusal_reads_exactly_as_a_declared_rule_refusal() {
    let (_home, session) = open(&RamDisk::new(), STRICT);
    let bound = outcomes(&session);
    let (home, _) = worth_query_open::HomeBuilder::<DeclaredLots>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    )
    .open()
    .unwrap();
    let declared = outcomes(&home.session(principal(&home, "stocker", OWNER)).unwrap());
    assert_eq!(format!("{bound:?}"), format!("{declared:?}"));
    foreign(bound[0].clone());
    heavy(bound[2].clone());
    let Err(err) = &bound[2] else {
        panic!("the load refuses")
    };
    let message = err.invariant().expect("invariant").message();
    for neighbour in ["73", "41", "114"] {
        assert!(!message.contains(neighbour), "{message}");
    }
}
