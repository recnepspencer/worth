//! A home opens only once every host-bound rule its program declares holds
//! exactly one closure made for it, over rows laid out exactly as the
//! program declares them. Every other builder refuses with the rule it
//! names, before it touches the media.

use worth_query_decl::lowering::{
    ChangedKey, RuleDecl, Watch, WorthBoundChangeRule, WorthBoundInvariant, WorthEntity, WorthRule,
};
use worth_query_decl::{
    lowering::RuleBinding, worth_program, BranchAuthorization, RebacPolicy, Scope, WorthEntity,
};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_open::{RamDisk, RamMedia};

use super::super::directory_open::{image, in_directory};
use super::super::fixture::HOME;
use super::{
    bound, config, Item, Kinds, Load, Lot, Lots, Stock, KINDS, LOAD, MISSING, OTHER, STRAY, STRICT,
    TWICE,
};

#[test]
fn a_home_missing_a_binding_refuses_at_every_opening_door() {
    let disk = RamDisk::new();
    unbound(
        worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&disk), config()).open(),
        KINDS,
    );
    let half = worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&disk), config());
    unbound(half.bind_invariant::<Load>(|_, _| Ok(())).open(), KINDS);
    let half = worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&disk), config());
    unbound(half.bind_changes::<Kinds>(|_| Ok(())).open(), LOAD);
    in_directory("bound-admission", |path| {
        let missing = |mode| worth_query_open::HomeBuilder::<Lots>::directory(path, mode, config());
        unbound(missing(CreateOnly).open(), KINDS);
        assert!(image(path).is_empty(), "nothing was created");
        unbound(missing(ExistingOnly).open(), KINDS);
        let isolated = missing(ExistingOnly)
            .recovery_source(worth_query_open::RecoveryOptions::new(HOME, [1; 32]));
        unbound(isolated.open_isolated(), KINDS);
        assert!(image(path).is_empty(), "nothing was created");
        let (home, _) = bound(missing(CreateOnly), STRICT).open().unwrap();
        home.close().unwrap();
    });
}

fn unbound<T>(outcome: Result<T, worth_query_host::Error>, rule: &str) {
    super::unbound(outcome, rule, MISSING);
}

#[test]
fn a_rule_bound_twice_refuses_rather_than_take_either_closure() {
    let builder = || {
        bound(
            worth_query_open::HomeBuilder::new(RamMedia::new(&RamDisk::new()), config()),
            STRICT,
        )
    };
    let twice = builder().bind_changes::<Kinds>(|_| Ok(()));
    super::unbound(twice.open(), KINDS, TWICE);
    let twice = builder().bind_invariant::<Load>(|_, _| Ok(()));
    super::unbound(twice.installed_release([1; 32]), LOAD, TWICE);
}

/// Declares [`Kinds`] while binding under its own name.
pub struct Renamed;

impl WorthBoundChangeRule for Renamed {
    const NAME: &'static str = "lot.renamed";
    const WATCH: &'static [Watch] = &[Watch::rows::<Item>()];
}

impl ::worth_query_decl::__macro::WorthDeclaration for Renamed {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Renamed {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Kinds>();
}

/// Declares the scoped [`Load`] while binding as a changed-row rule.
pub struct Changeling;

impl WorthBoundChangeRule for Changeling {
    const NAME: &'static str = LOAD;
    const WATCH: &'static [Watch] = &[Watch::rows::<Item>()];
}

impl ::worth_query_decl::__macro::WorthDeclaration for Changeling {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Changeling {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Load>();
}

worth_program! {
    pub struct Renaming;
    name: "lot.program",
    version: 1,


    declare: [Renamed, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Changelings;
    name: "lot.program",
    version: 1,


    declare: [Changeling, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_closure_made_for_another_declaration_refuses() {
    let media = || RamMedia::new(&RamDisk::new());
    let stray = worth_query_open::HomeBuilder::<Renaming>::new(media(), config())
        .bind_changes::<Renamed>(|_| Ok(()));
    super::unbound(stray.open(), "lot.renamed", STRAY);
    let wrong = worth_query_open::HomeBuilder::<Changelings>::new(media(), config());
    super::unbound(
        wrong.bind_changes::<Changeling>(|_| Ok(())).open(),
        LOAD,
        OTHER,
    );
}

/// Named, typed and following like [`Load`] but scoped by row, and
/// declaring [`Load`]'s own declaration as its rule.
pub struct TwinLoad;

impl WorthBoundInvariant for TwinLoad {
    const NAME: &'static str = LOAD;
    type Entity = Item;

    fn prepare_scope(changed: ChangedKey<'_, Item>) -> Scope<Item> {
        Scope::row(changed.entity())
    }
}

impl ::worth_query_decl::__macro::WorthDeclaration for TwinLoad {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for TwinLoad {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Load>();
}

worth_program! {
    pub struct Twins;
    name: "lot.program",
    version: 1,


    declare: [Kinds, TwinLoad, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_closure_made_for_a_same_named_twin_never_decides_the_rule() {
    let twin = || RuleBinding::invariant::<TwinLoad>(|_, _| Ok(()));
    assert!(matches!(
        RuleDecl::of::<TwinLoad>().decided_by(Some(twin())),
        Err(worth_query_decl::Error::RuleBinding { rule, reason }) if rule == LOAD && reason == OTHER
    ));
    let builder =
        worth_query_open::HomeBuilder::<Twins>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_changes::<Kinds>(|_| Ok(()))
            .bind_invariant::<TwinLoad>(|_, _| Ok(()));
    super::unbound(builder.open(), LOAD, OTHER);
}

/// `lot.item` with its kind and weight in each other's slots: the same
/// name, owner, key, table and slot types, laid out otherwise.
#[derive(WorthEntity)]
#[worth(name = "lot.item", owned_by = Lot, key = slot)]
pub struct SwappedItem {
    pub slot: u16,
    pub weight: i64,
    pub kind: i64,
}

/// A load bound over the swapped layout, which would sum kinds as weights.
pub struct SwappedLoad;

impl WorthBoundInvariant for SwappedLoad {
    const NAME: &'static str = "lot.swapped_load";
    type Entity = SwappedItem;

    fn prepare_scope(changed: ChangedKey<'_, SwappedItem>) -> Scope<SwappedItem> {
        Scope::children_of(changed.parent())
    }
}

impl ::worth_query_decl::__macro::WorthDeclaration for SwappedLoad {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for SwappedLoad {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<SwappedLoad>();
}

worth_program! {
    pub struct Swapped;
    name: "lot.program",
    version: 1,


    declare: [SwappedLoad, Lot, Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_rule_over_rows_laid_out_otherwise_refuses_before_the_media() {
    assert_eq!(SwappedItem::ENTITY.table(), Item::ENTITY.table());
    in_directory("bound-reshaped", |path| {
        let builder =
            worth_query_open::HomeBuilder::<Swapped>::directory(path, CreateOnly, config())
                .bind_invariant::<SwappedLoad>(|_, rows| {
                let mut weight = 0;
                for row in rows.iter() {
                    weight += row.get(SwappedItem::WEIGHT)?;
                }
                assert!(weight >= 0);
                Ok(())
            });
        match builder
            .open()
            .map_err(worth_query_runtime::error_into_inner)
        {
            Err(worth_query_runtime::ErrorInner::Declaration(refused)) => assert!(matches!(
                *refused,
                worth_query_decl::Error::InvalidDeclaration { item, reason }
                    if item == "lot.swapped_load" && reason.contains("declared otherwise")
            )),
            Err(other) => panic!("expected the reshaped rule refused, got {other:?}"),
            Ok(_) => panic!("expected the reshaped rule refused"),
        }
        assert!(image(path).is_empty(), "nothing was created");
    });
}

#[test]
fn governed_release_requires_exact_bindings() {
    let defaults = worth_query_open::DeliveryPolicy::default();
    let invalid = config().delivery(worth_query_open::DeliveryPolicy {
        live_retry_initial: defaults.live_retry_cap,
        live_retry_cap: defaults.live_retry_initial,
        ..defaults
    });
    let builder =
        |config| worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&RamDisk::new()), config);
    let admitted = [
        builder(config()).installed_release([1; 32]).is_ok(),
        bound(builder(config()), STRICT)
            .installed_release([1; 32])
            .is_ok(),
        bound(builder(invalid), STRICT)
            .installed_release([1; 32])
            .is_ok(),
    ];
    let lean = include_str!("../../../../../proofs/lean/HostSoundness/SettleBoundary.lean");
    let vector = format!("def releaseVector : List Bool := {admitted:?}");
    assert!(lean.lines().any(|line| line == vector), "{vector}");
}
