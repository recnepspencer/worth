//! A session lands a merge only as the rights it holds when landing allow:
//! a review it read before its merge right lapsed, or before its
//! emergency elevation expired, lands nothing; a live query open on the
//! target sees what a landing brought. An approval rule triggered by a
//! counter field holds only the merges that change that counter.

use std::num::NonZeroU8;
use std::time::Duration;

use worth_query_decl::{
    worth_program, Ability, ApprovalRule, ApprovalTrigger, BoundedString, BranchAuthorization,
    BranchPolicyDecl, Counter, EntityRef, QuorumExpr, RebacPolicy, WorthAction, WorthBranch,
    WorthBranchPolicy, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, BreakGlassReason, BreakGlassRequest, CursorKey, Error, GrantTarget, Home,
    HomeConfig, LandingOutcome, LandingRequest, ManualClock, Pace, RamDisk, RamMedia, Resolutions,
    Rights, Run, ScopeKey, Session, MAIN,
};

use super::fixture::{clock, grant, text, Held, Seen, HOME};

#[derive(WorthSchema)]
#[worth(entity = "depot.bin")]
pub struct Bin {
    pub name: BoundedString<32>,
    pub stock: Counter,
}

#[derive(WorthAction)]
#[worth(action = "depot.restock", writes(Bin))]
pub struct Restock {}

#[derive(WorthQuery)]
#[worth(query = "depot.bins", from = Bin, public, order_by(name))]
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

impl WorthBranchPolicy for Stocktake {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("depot.stocktake", &[], &[COUNTED]);
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Stocktake)]
pub struct Main;

worth_program! {
    pub struct Depot;
    name: "depot", entities: [Bin], queries: [Bins], actions: [Restock],
    branches: [Main], policies: [Stocktake],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const ROWS: GrantTarget = GrantTarget::Scope(ScopeKey::new(0));
const KEEPER: &[Ability] = &[Ability::Read, Ability::Write, Ability::Merge];
const READER: &[Ability] = &[Ability::Read];

fn home() -> (Home<Depot>, std::sync::Arc<ManualClock>) {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = Home::<Depot>::open(RamMedia::new(&RamDisk::new()), config)
        .expect("the depot home opens")
        .0;
    (home, clock)
}

/// Registers `name` holding `rows` on the bins and `main` on the main
/// branch, and opens its session.
fn member(home: &Home<Depot>, name: &str, rows: &[Ability], main: &[Ability]) -> Session<Depot> {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .unwrap();
    grant(home, (name, who), rows, ROWS);
    let on_main = format!("{name}@main");
    grant(home, (&on_main, who), main, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

fn restock(
    session: &Session<Depot>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, Depot, Restock>) -> Result<(), Error>,
) {
    session
        .act::<Restock, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
        .unwrap();
}

fn bin(session: &Session<Depot>, name: &str) -> EntityRef<Bin> {
    let fresh = Bin {
        name: text(name),
        stock: Counter::new(0),
    };
    let acted = session.act::<Restock, _>(Run::Fresh, session.principal(), None, |w| {
        w.insert(Bin {
            name: fresh.name.clone(),
            stock: Counter::new(0),
        })
    });
    acted.and_then(Acted::executed).unwrap().0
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

fn landing(source: BranchId) -> LandingRequest {
    LandingRequest {
        source,
        resolutions: Resolutions::new(),
    }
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
    restock(session, |w| w.set(bin, Bin::NAME, text(name)));
}

fn refused(outcome: Result<LandingOutcome, Error>) {
    assert!(matches!(outcome, Err(Error::Authz(_))), "{outcome:?}");
}

#[test]
fn an_approval_rule_on_a_counter_holds_only_merges_changing_that_counter() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let bob = member(&home, "bob", READER, &[Ability::Approve, Ability::Read]);
    let bolts = bin(&alice, "bolts");
    let renamed = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    let outcome = alice.branches().try_land(&landing(renamed));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    let counted = feature(&alice, "count", |alice| {
        restock(alice, |w| w.add(bolts, Bin::STOCK, 3))
    });
    let LandingOutcome::NotReady(review) = alice.branches().try_land(&landing(counted)).unwrap()
    else {
        panic!("a change of the counter waits for an approval");
    };
    let approvals = &review.readiness().approvals;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].0, COUNTED.id());
    assert!(!approvals[0].1.met);
    bob.branches()
        .approve(MAIN, counted, review.digest())
        .unwrap();
    let outcome = alice.branches().try_land(&landing(counted));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
}

#[test]
fn a_target_with_an_approval_rule_merges_by_commit_whatever_changed_and_every_preview_says_so() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let bob = member(&home, "bob", READER, &[Ability::Approve, Ability::Read]);
    let (shown, hidden) = (bin(&alice, "shown"), bin(&alice, "hidden"));
    let limited = member(&home, "limited", &[], KEEPER);
    grant(
        &home,
        ("limited@shown", limited.principal()),
        READER,
        GrantTarget::Entity(shown.id()),
    );
    for (line, counts) in [("rename", false), ("count", true)] {
        // The straight line changes a row everyone here reads. Only the
        // hidden row's counter can trigger the rule.
        let source = feature(&alice, line, |alice| {
            rename(alice, shown, line);
            if counts {
                restock(alice, |w| w.add(hidden, Bin::STOCK, 3));
            }
        });
        let preview = |by: &Session<Depot>| {
            let branches = by.branches();
            branches.preview_merge(source, &Resolutions::new()).unwrap()
        };
        assert!(limited.pin().unwrap().view(hidden).is_err());
        assert!(!preview(&limited).fast_forward());
        let review = preview(&alice);
        assert!(!review.fast_forward());
        if counts {
            let digest = review.digest();
            bob.branches().approve(MAIN, source, digest).unwrap();
        }
        let outcome = alice.branches().try_land(&landing(source));
        assert!(
            matches!(outcome, Ok(LandingOutcome::Landed { .. })),
            "{outcome:?}"
        );
        let log = alice.commit_log(None, 1).unwrap();
        assert_eq!(log.records()[0].parents().len(), 2);
    }
}

#[test]
fn a_merge_right_lapsed_since_the_review_lands_nothing() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let bolts = bin(&alice, "bolts");
    let source = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    let review = alice
        .branches()
        .preview_merge(source, &Resolutions::new())
        .unwrap();
    assert!(review.landed().is_some(), "the review shows it landing");
    let who = alice.principal();
    grant(
        &home,
        ("alice@main", who),
        READER,
        GrantTarget::Branch(MAIN),
    );
    refused(alice.branches().try_land(&landing(source)));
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
    let bolts = bin(&keeper, "bolts");
    let request = BreakGlassRequest {
        principal: alice.principal(),
        branch: MAIN,
        target: GrantTarget::Branch(MAIN),
        rights: Rights::of(&[Ability::Merge]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("stocktake: the keeper is away").unwrap(),
    };
    home.governance().activate_break_glass(&request).unwrap();
    let first = feature(&keeper, "first", |keeper| rename(keeper, bolts, "nuts"));
    let outcome = alice.branches().try_land(&landing(first));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    let second = feature(&keeper, "second", |keeper| rename(keeper, bolts, "washers"));
    clock.advance(Duration::from_secs(61)).unwrap();
    refused(alice.branches().try_land(&landing(second)));
    assert_eq!(names(&alice), ["nuts"]);
}

#[test]
fn a_live_query_on_the_target_sees_what_a_landing_brought() {
    let (home, _) = home();
    let alice = member(&home, "alice", KEEPER, KEEPER);
    let carol = member(&home, "carol", READER, READER);
    let bolts = bin(&alice, "bolts");
    let mut page = Held::new(carol.live(Bins, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    let source = feature(&alice, "rename", |alice| rename(alice, bolts, "nuts"));
    assert_eq!(page.poll(), Seen::Quiet, "main has not moved");
    let outcome = alice.branches().try_land(&landing(source));
    assert!(
        matches!(outcome, Ok(LandingOutcome::Landed { .. })),
        "{outcome:?}"
    );
    assert_eq!(page.poll(), Seen::Rows(1));
    assert_eq!(named(page.rows()), ["nuts"]);
}
