//! A home opens only once every host-bound rule its program declares holds
//! exactly one closure made for it. Every other builder refuses with the
//! rule it names, before it touches the media.

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, RuleDecl, Watch, WorthBoundChangeRule,
    WorthRule,
};
use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_host::{Home, RamDisk, RamMedia};

use super::super::directory_open::{image, in_directory};
use super::super::fixture::HOME;
use super::{
    bound, config, Item, Kinds, Load, Lot, Lots, Stock, KINDS, LOAD, MISSING, OTHER, STRAY, STRICT,
    TWICE,
};

#[test]
fn a_home_missing_a_binding_refuses_at_every_opening_door() {
    let disk = RamDisk::new();
    unbound(Home::<Lots>::open(RamMedia::new(&disk), config()), KINDS);
    let half = Home::<Lots>::builder(RamMedia::new(&disk), config());
    unbound(half.bind_invariant::<Load>(|_, _| Ok(())).open(), KINDS);
    let half = Home::<Lots>::builder(RamMedia::new(&disk), config());
    unbound(half.bind_changes::<Kinds>(|_| Ok(())).open(), LOAD);
    in_directory("bound-admission", |path| {
        let missing = |mode| Home::<Lots>::directory(path, mode, config());
        unbound(missing(CreateOnly).open(), KINDS);
        assert!(image(path).is_empty(), "nothing was created");
        unbound(missing(ExistingOnly).open(), KINDS);
        let isolated = missing(ExistingOnly).recovery_source(HOME, [1; 32]);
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
            Home::builder(RamMedia::new(&RamDisk::new()), config()),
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

impl WorthRule for Renamed {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Kinds>();
}

/// Declares the scoped [`Load`] while binding as a changed-row rule.
pub struct Changeling;

impl WorthBoundChangeRule for Changeling {
    const NAME: &'static str = LOAD;
    const WATCH: &'static [Watch] = &[Watch::rows::<Item>()];
}

impl WorthRule for Changeling {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Load>();
}

worth_program! {
    pub struct Renaming;
    name: "lot.program",
    version: 1,
    entities: [Lot, Item],
    rules: [Renamed],
    actions: [Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Changelings;
    name: "lot.program",
    version: 1,
    entities: [Lot, Item],
    rules: [Changeling],
    actions: [Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_closure_made_for_another_declaration_refuses() {
    let media = || RamMedia::new(&RamDisk::new());
    let stray = Home::<Renaming>::builder(media(), config()).bind_changes::<Renamed>(|_| Ok(()));
    super::unbound(stray.open(), "lot.renamed", STRAY);
    let wrong = Home::<Changelings>::builder(media(), config());
    super::unbound(
        wrong.bind_changes::<Changeling>(|_| Ok(())).open(),
        LOAD,
        OTHER,
    );
}
