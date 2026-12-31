//! A session lands a merge only as the rights it holds when landing allow:
//! a review it read before its merge right lapsed, or before its
//! emergency elevation expired, lands nothing; a live query open on the
//! target sees what a landing brought. An approval rule triggered by a
//! counter field holds only the merges that change that counter.

use std::num::NonZeroU8;
use std::time::Duration;
use worth_query_ops::BreakGlassReason;
use worth_query_ops::OpsReadinessExt;

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Counter, EntityRef, QuorumExpr,
    RebacPolicy, Rights, ScopeKey, WorthBinaryValue, WorthBranch, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Acted, BranchId, Draft, Error, GrantTarget, Home, LandingOutcome, Pace, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::BreakGlassRequest;

use super::fixture::{clock, grant, seeded, text, Held, Seen, HOME};

#[derive(WorthEntity)]
#[worth(name = "depot.bin")]
pub struct Bin {
    pub name: BoundedString<32>,
    pub stock: Counter,
}

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "depot.op")]
#[repr(u8)]
pub enum RestockOp {
    InsertBin {
        name: BoundedString<32>,
    } = 1,
    RenameBin {
        bin: EntityRef<Bin>,
        name: BoundedString<32>,
    } = 2,
    AddStock {
        bin: EntityRef<Bin>,
        delta: i64,
    } = 3,
}

#[worth_query_host::action(name = "depot.restock", writes(Bin))]
pub fn restock_action(
    w: &mut Draft<'_, Depot, Restock>,
    op: RestockOp,
) -> Result<Option<EntityRef<Bin>>, Error> {
    match op {
        RestockOp::InsertBin { name } => Ok(Some(w.insert(Bin {
            name,
            stock: Counter::new(0),
        })?)),
        RestockOp::RenameBin { bin, name } => {
            w.set(bin, Bin::NAME, name)?;
            Ok(None)
        }
        RestockOp::AddStock { bin, delta } => {
            w.add(bin, Bin::STOCK, delta)?;
            Ok(None)
        }
    }
}

pub type Restock = RestockAction;

#[derive(WorthQuery)]
#[worth(name = "depot.bins", from = Bin, public, order_by(name))]
pub struct Bins;

const COUNTED: ApprovalRule = ApprovalRule::new(
    "depot.counted",
    ApprovalTrigger::field(Bin::STOCK),
    QuorumExpr::AtLeast {
        count: NonZeroU8::MIN,
        ability: Ability::Approve,
        distinct_from_authors: true,
    },
);

pub struct Stocktake;

impl ::worth_query_decl::__macro::WorthDeclaration for Stocktake {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Stocktake {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("depot.stocktake", &[], &[COUNTED]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Stocktake, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Depot;
    name: "depot",


    declare: [Stocktake, Main, Bin, Restock, Bins],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const ROWS: GrantTarget = GrantTarget::Scope(ScopeKey::DEFAULT);
const KEEPER: &[Ability] = &[Ability::Read, Ability::Write, Ability::Merge];
const READER: &[Ability] = &[Ability::Read];

fn home() -> (Home<Depot>, std::sync::Arc<ManualClock>) {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = worth_query_open::HomeBuilder::<Depot>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .expect("the depot home opens")
        .0;
    (home, clock)
}

/// Registers `name` holding `rows` on the bins and `main` on the main
/// branch, and opens its session.
fn member(home: &Home<Depot>, name: &str, rows: &[Ability], main: &[Ability]) -> Session<Depot> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    grant(home, (name, who), rows, ROWS);
    let on_main = format!("{name}@main");
    grant(home, (&on_main, who), main, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

fn restock(session: &Session<Depot>, op: RestockOp) -> Option<EntityRef<Bin>> {
    session
        .act(Run::fresh(Restock { op }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// A bin `session` stocks on main before main closes to direct writes.
fn bin(home: &Home<Depot>, session: &Session<Depot>, name: &str) -> EntityRef<Bin> {
    let acted = seeded(home, || {
        session.act(Run::fresh(Restock {
            op: RestockOp::InsertBin { name: text(name) },
        }))
    });
    acted.and_then(Acted::executed).unwrap().0.unwrap()
}

/// A feature branch `session` forks from main and writes with `write`;
/// the session ends back on main.
fn feature(session: &Session<Depot>, name: &str, write: impl FnOnce(&Session<Depot>)) -> BranchId {
    let feature = session.branches().create(name).unwrap();
    session.branches().switch(feature).unwrap();
    write(session);
    session.branches().switch(MAIN).unwrap();
    feature
}

fn named(rows: &[worth_query_host::DisclosedEntity<Bin>]) -> Vec<String> {
    let name = |row: &worth_query_host::DisclosedEntity<Bin>| row.decode().unwrap().name;
    rows.iter()
        .map(|row| name(row).as_str().to_owned())
        .collect()
}

/// The names of the bins `session` reads on its branch.
fn names(session: &Session<Depot>) -> Vec<String> {
    named(session.pin().unwrap().query(Bins).unwrap().rows())
}

/// `session` renames `bin` to `name`.
fn rename(session: &Session<Depot>, bin: EntityRef<Bin>, name: &str) {
    restock(
        session,
        RestockOp::RenameBin {
            bin,
            name: text(name),
        },
    );
}

fn refused(outcome: Result<LandingOutcome<Depot>, Error>) {
    assert!(
        matches!(outcome, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{outcome:?}"
    );
}

#[test]
fn an_approval_rule_on_a_counter_holds_only_merges_changing_that_counter() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let bob = member(&home, "bob", READER, &[Ability::Approve, Ability::Read]);
    let bolts = bin(&home, &alice, "bolts");
    let renamed = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    let outcome = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(renamed))
        .and_then(|review| review.commit(None, None));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    let counted = feature(&alice, "count", |alice| {
        restock(
            alice,
            RestockOp::AddStock {
                bin: bolts,
                delta: 3,
            },
        );
    });
    let LandingOutcome::NotReady { review, .. } = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(counted))
        .and_then(|review| review.commit(None, None))
        .unwrap()
    else {
        panic!("a change of the counter waits for an approval");
    };
    let approvals = &review.readiness().unwrap().details().approvals;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].0, COUNTED.id());
    assert!(!approvals[0].1.met());
    let approval = bob.branches().approve(review.proposal().unwrap()).unwrap();
    let outcome = review.commit(Some(&approval), None);
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
}

#[test]
fn a_merge_right_lapsed_since_the_review_lands_nothing() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let bolts = bin(&home, &alice, "bolts");
    let source = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    let review = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(
        review.with_candidate(|_| Ok(())).is_ok(),
        "the review shows it landing"
    );
    let who = alice.principal();
    grant(
        &home,
        ("alice@main", who),
        READER,
        GrantTarget::Branch(MAIN),
    );
    refused(review.commit(None, None));
    assert_eq!(names(&alice), ["bolts"]);
}

#[test]
fn an_expired_emergency_merge_right_lands_nothing() {
    let (home, clock) = home();
    let alice = member(
        &home,
        "alice",
        KEEPER,
        &[Ability::Read, Ability::BreakGlass],
    );
    let keeper = member(&home, "keeper", KEEPER, KEEPER);
    let bolts = bin(&home, &keeper, "bolts");
    let request = BreakGlassRequest {
        principal: alice.principal(),
        branch: MAIN,
        target: GrantTarget::Branch(MAIN),
        rights: Rights::of(&[Ability::Merge]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("stocktake: the keeper is away").unwrap(),
    };
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .activate_break_glass(&request)
        .unwrap();
    let first = feature(&keeper, "first", |keeper| rename(keeper, bolts, "nuts"));
    let outcome = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(first))
        .and_then(|review| review.commit(None, None));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    let second = feature(&keeper, "second", |keeper| rename(keeper, bolts, "washers"));
    clock.advance(Duration::from_secs(61)).unwrap();
    refused(
        alice
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(second))
            .and_then(|review| review.commit(None, None)),
    );
    assert_eq!(names(&alice), ["nuts"]);
}

#[test]
fn a_live_query_on_the_target_sees_what_a_landing_brought() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let carol = member(&home, "carol", READER, READER);
    let bolts = bin(&home, &alice, "bolts");
    let mut page = Held::new(carol.live(Bins, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    let source = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    assert_eq!(page.poll(), Seen::Quiet, "main has not moved");
    let outcome = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .and_then(|review| review.commit(None, None));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    assert_eq!(page.poll(), Seen::Rows(1));
    assert_eq!(named(page.rows()), ["nuts"]);
}
