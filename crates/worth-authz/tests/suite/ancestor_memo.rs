//! One access remembers each ancestor's inherited grants: rows under a shared
//! folder chain expand it once, the rows themselves are not remembered,
//! answers match a fresh access per row, and a traversal over budget fails
//! however many decisions came first, on the complete and early-exit paths
//! alike.

use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, Error, GrantTarget, RebacPolicy, Rights,
    RowRef,
};
use worth_id::EntityId;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, row, FactWorld, Seed, MAIN, PARENT};

const DEPTH: u64 = 64;
const FILES: u64 = 1_000;

fn folder(level: u64) -> EntityId {
    row(1, level).entity()
}

/// Folders `0 <- 1 <- ... <- DEPTH-1` (each inherits from the one above),
/// `FILES` files in the deepest folder, and a team granted read at the top,
/// write at level 5 and denied write at level 10, so a deny can reach.
fn folder_chain() -> FactWorld {
    let mut world = FactWorld::new();
    let (alice, team) = (principal(1), principal(10));
    world.join(alice, team);
    for level in 1..DEPTH {
        world.relate(folder(level), folder(level - 1));
    }
    for file in 0..FILES {
        world.relate(row(1, 1_000 + file).entity(), folder(DEPTH - 1));
    }
    world.allow(team, &[Ability::Read], GrantTarget::Entity(folder(0)));
    world.allow(team, &[Ability::Write], GrantTarget::Entity(folder(5)));
    world.deny(team, &[Ability::Write], GrantTarget::Entity(folder(10)));
    world
}

#[test]
fn sibling_rows_expand_their_shared_folder_chain_once() {
    let world = folder_chain();
    let facts = CountingFacts::new(&world, Voucher::Unknown);
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let access = Authorizer::new(&facts, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    for file in 0..FILES {
        let file = row(1, 1_000 + file);
        assert_eq!(
            access.rights_on_row(file).expect("rights"),
            Rights::of(&[Ability::Read]),
            "read from the top folder; write allowed at 5 but denied at 10"
        );
        assert_eq!(
            access.check(Ability::Write, file).expect("decision"),
            Decision::Denied(DenialReason::ExplicitDeny)
        );
    }
    for level in 0..DEPTH {
        assert_eq!(facts.expansions_of(folder(level)), 1, "folder {level}");
        assert_eq!(
            facts.grant_reads_of(GrantTarget::Entity(folder(level))),
            1,
            "grants of folder {level}"
        );
    }
    let (distinct, total) = facts.expansions();
    assert_eq!(distinct, (DEPTH + FILES) as usize);
    assert_eq!(
        total,
        (DEPTH + 2 * FILES) as usize,
        "each file is decided twice and, being a leaf, re-read each time"
    );
}

/// A random hierarchy with cycles and diamonds, grants and denies to several
/// groups, and principals spread over them.
fn tangled_world(seed: u64) -> FactWorld {
    let mut world = FactWorld::new();
    let mut seed = Seed(seed);
    for member in 1..12 {
        world.join(principal(member), principal(20 + seed.below(6)));
    }
    for slot in 0..80 {
        for _ in 0..1 + seed.below(2) {
            world.relate(row(1, slot).entity(), row(1, seed.below(80)).entity());
        }
    }
    for _ in 0..40 {
        let subject = principal(20 + seed.below(6));
        let target = GrantTarget::Entity(row(1, seed.below(80)).entity());
        let ability = Ability::ALL[seed.below(6) as usize];
        if seed.below(5) == 0 {
            world.deny(subject, &[ability], target);
        } else {
            world.allow(subject, &[ability, Ability::Read], target);
        }
    }
    world
}

#[test]
fn a_shared_access_decides_every_row_as_a_fresh_access_does() {
    let policy = RebacPolicy::new().inherit_through(PARENT);
    for seed in [0x51b1, 0x7e57, 0xd1ce] {
        let world = tangled_world(seed);
        let authorizer = Authorizer::new(&world, &policy);
        let mut order = Seed(seed ^ 0xff);
        for who in 1..12 {
            let audience = Audience::new(principal(who), MAIN, at(0));
            let shared = authorizer.access(audience).expect("access");
            for _ in 0..120 {
                let target = row(1, order.below(80));
                let fresh = authorizer.access(audience).expect("access");
                assert_eq!(
                    shared.rights_on_row(target).expect("shared rights"),
                    fresh.rights_on_row(target).expect("fresh rights"),
                    "principal {who}, {target:?}"
                );
                let ability = Ability::ALL[order.below(6) as usize];
                assert_eq!(
                    shared.check(ability, target).expect("shared decision"),
                    authorizer
                        .access(audience)
                        .expect("access")
                        .check(ability, target)
                        .expect("fresh"),
                );
            }
        }
    }
}

#[test]
fn a_row_over_budget_fails_closed_whatever_was_decided_before() {
    let mut world = FactWorld::new();
    for level in 1..30 {
        world.relate(folder(level), folder(level - 1));
    }
    let (shallow, deep) = (row(1, 100), row(1, 101));
    world
        .relate(shallow.entity(), folder(3))
        .relate(deep.entity(), folder(29));
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(folder(0)),
    );
    let policy = RebacPolicy::new()
        .inherit_through(PARENT)
        .with_traversal_budget(10);
    let authorizer = Authorizer::new(&world, &policy);
    let audience = Audience::new(principal(1), MAIN, at(0));
    let over = Err(Error::TraversalBudgetExceeded { budget: 10 });

    let warmed = authorizer.access(audience).expect("access");
    assert_eq!(
        warmed.rights_on_row(shallow),
        Ok(Rights::of(&[Ability::Read]))
    );
    assert_eq!(warmed.rights_on_row(deep), over);
    assert_eq!(
        warmed.rights_on_row(deep),
        over,
        "a refusal is not memoized"
    );

    let cold = authorizer.access(audience).expect("access");
    assert_eq!(cold.rights_on_row(deep), over);
    assert_eq!(
        cold.rights_on_row(shallow),
        Ok(Rights::of(&[Ability::Read]))
    );
}

/// Read on `target` for principal 1, decided by a fresh access on each path:
/// the complete traversal (no voucher) and the early-exit search an honest
/// no-deny voucher enables.
fn read_on_both_paths(world: &FactWorld, budget: usize, target: RowRef) -> Vec<Decided> {
    let policy = RebacPolicy::new()
        .inherit_through(PARENT)
        .with_traversal_budget(budget);
    [Voucher::Unknown, Voucher::Honest]
        .into_iter()
        .map(|voucher| {
            let facts = CountingFacts::new(world, voucher);
            Authorizer::new(&facts, &policy)
                .access(Audience::new(principal(1), MAIN, at(0)))
                .expect("access")
                .decide(target, Rights::of(&[Ability::Read]))
        })
        .collect()
}

type Decided = Result<Decision, Error>;

fn over(budget: usize) -> Vec<Decided> {
    vec![Err(Error::TraversalBudgetExceeded { budget }); 2]
}

#[test]
fn deciding_an_ancestor_first_never_lifts_a_row_over_budget() {
    let mut world = FactWorld::new();
    for level in 1..=10 {
        world.relate(folder(level), folder(level - 1));
    }
    let leaf = row(1, 100);
    world.relate(leaf.entity(), folder(10));
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(folder(0)),
    );
    let read = Rights::of(&[Ability::Read]);
    let over = Err(Error::TraversalBudgetExceeded { budget: 10 });
    assert_eq!(read_on_both_paths(&world, 10, leaf), vec![over.clone(); 2]);

    let policy = RebacPolicy::new()
        .inherit_through(PARENT)
        .with_traversal_budget(10);
    for voucher in [Voucher::Unknown, Voucher::Honest] {
        let facts = CountingFacts::new(&world, voucher);
        let warmed = Authorizer::new(&facts, &policy)
            .access(Audience::new(principal(1), MAIN, at(0)))
            .expect("access");
        let (top_ten, eleven) = (row(1, 9), row(1, 10));
        assert_eq!(warmed.decide(top_ten, read), Ok(Decision::Allowed));
        assert_eq!(warmed.decide(eleven, read), over, "{voucher:?}");
        assert_eq!(warmed.decide(leaf, read), over, "{voucher:?}");
        assert_eq!(
            warmed.rights_on_row(leaf),
            Err(Error::TraversalBudgetExceeded { budget: 10 })
        );
    }
}

#[test]
fn a_wide_fan_out_shares_one_budget() {
    let mut world = FactWorld::new();
    let (leaf, top) = (row(1, 1_000), row(1, 2_000).entity());
    for parent in 0..100 {
        world
            .relate(leaf.entity(), folder(parent))
            .relate(folder(parent), top);
    }
    world.allow(principal(1), &[Ability::Read], GrantTarget::Entity(top));
    assert_eq!(read_on_both_paths(&world, 5, leaf), over(5));
    assert_eq!(
        read_on_both_paths(&world, 102, leaf),
        vec![Ok(Decision::Allowed); 2],
        "the leaf, its hundred parents and the top fit exactly"
    );
}

#[test]
fn both_paths_refuse_at_the_same_budget_boundary() {
    let mut chain = FactWorld::new();
    let (leaf, p1, p2) = (row(1, 1), folder(11), folder(12));
    chain.relate(leaf.entity(), p1).relate(p1, p2);
    chain.allow(principal(1), &[Ability::Read], GrantTarget::Entity(p2));
    assert_eq!(read_on_both_paths(&chain, 2, leaf), over(2));
    assert_eq!(
        read_on_both_paths(&chain, 3, leaf),
        vec![Ok(Decision::Allowed); 2]
    );

    let mut dag = FactWorld::new();
    let (a1, a2) = (folder(21), folder(22));
    dag.relate(leaf.entity(), p1)
        .relate(leaf.entity(), p2)
        .relate(p1, a1)
        .relate(p2, a2);
    for ancestor in [a1, a2] {
        dag.allow(
            principal(1),
            &[Ability::Read],
            GrantTarget::Entity(ancestor),
        );
    }
    assert_eq!(read_on_both_paths(&dag, 3, leaf), over(3));
    assert_eq!(
        read_on_both_paths(&dag, 4, leaf),
        vec![
            Err(Error::TraversalBudgetExceeded { budget: 4 }),
            Ok(Decision::Allowed)
        ],
        "the complete path must expand all five; early exit settles on a1, \
         the fourth entity it discovers, and never needs a2"
    );
    assert_eq!(
        read_on_both_paths(&dag, 5, leaf),
        vec![Ok(Decision::Allowed); 2]
    );
}

#[test]
fn leaf_rows_are_re_read_while_their_shared_parent_is_remembered() {
    let mut world = FactWorld::new();
    let (parent, top) = (folder(1), folder(0));
    world.relate(parent, top);
    world.allow(principal(1), &[Ability::Read], GrantTarget::Entity(top));
    let leaves: Vec<RowRef> = (0..200).map(|slot| row(1, 1_000 + slot)).collect();
    for leaf in &leaves {
        world.relate(leaf.entity(), parent);
    }
    let facts = CountingFacts::new(&world, Voucher::Unknown);
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let access = Authorizer::new(&facts, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    for _ in 0..3 {
        for &leaf in &leaves {
            assert_eq!(access.rights_on_row(leaf), Ok(Rights::of(&[Ability::Read])));
        }
    }
    for ancestor in [parent, top] {
        assert_eq!(facts.expansions_of(ancestor), 1);
        assert_eq!(facts.grant_reads_of(GrantTarget::Entity(ancestor)), 1);
    }
    for leaf in leaves {
        assert_eq!(facts.expansions_of(leaf.entity()), 3, "not memoized");
        assert_eq!(facts.grant_reads_of(GrantTarget::Entity(leaf.entity())), 3);
    }
}

#[test]
fn distinct_vendors_share_their_region_but_keep_local_denies() -> Result<(), Error> {
    let mut world = FactWorld::new();
    let region = folder(0);
    let who = principal(1);
    world.allow(
        who,
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Entity(region),
    );
    world.deny(
        who,
        &[Ability::ReadSensitive],
        GrantTarget::Entity(folder(2)),
    );
    for vendor in 1..=4 {
        world.relate(folder(vendor), region);
        world.relate(folder(10 + vendor), folder(vendor));
    }
    let facts = CountingFacts::new(&world, Voucher::Unknown);
    let policy = RebacPolicy::new()
        .inherit_through(PARENT)
        .with_traversal_budget(3);
    let audience = Audience::new(who, MAIN, at(0));
    let shared = Authorizer::new(&facts, &policy).access(audience)?;
    for vendor in [1, 2, 3, 4, 2] {
        let item = row(1, 10 + vendor);
        let fresh = Authorizer::new(&world, &policy).access(audience)?;
        let rights = shared.rights_on_row(item)?;
        assert_eq!(rights, fresh.rights_on_row(item)?);
        assert!(rights.covers(Rights::of(&[Ability::Read])));
        assert_eq!(
            rights.covers(Rights::of(&[Ability::ReadSensitive])),
            vendor != 2
        );
    }
    assert_eq!(facts.expansions_of(region), 1);
    assert_eq!(facts.grant_reads_of(GrantTarget::Entity(region)), 1);
    Ok(())
}
