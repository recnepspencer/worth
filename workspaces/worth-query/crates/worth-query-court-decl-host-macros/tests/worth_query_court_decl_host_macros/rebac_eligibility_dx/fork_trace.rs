//! Seeded forks of a site on each medium, each a trace of
//! specs/quint/semantic_git/SemanticGitTrace.qnt: a nested fork's reader outlives
//! its parent's lease and the chain is released once it closes, and a promotion
//! whose reply was lost is recovered once after its fork is gone.
use std::time::Duration;

use worth_dst::DstRunner;
use worth_query_host::facade::branches::PromotionFate;
use worth_query_host::facade::forks::{BranchLease, ForkMaintenance, ForkSpec};
use worth_query_host::facade::storage::LeaseState;

use super::forked_home::{on_each_medium, ForkedHome, SandboxFork};
use super::*;
use crate::semantic_git_trace::{answered, reopened, run, volatile, Held, Took};

const LEASE: BranchLease = BranchLease::hours(1);

fn took(took: &'static str, id: u64) -> Took {
    Took {
        took,
        id,
        ..Took::default()
    }
}

fn forked(parent: u64) -> Took {
    let change = "sandbox";
    Took {
        change,
        ..took("ForkEnvironment", parent)
    }
}

fn lease(state: LeaseState) -> &'static str {
    match state {
        LeaseState::Active => "Active",
        LeaseState::Expiring => "Expiring",
        LeaseState::Expired => "Expired",
    }
}

/// The reply, and the leases of the forks the court still holds, by the model's
/// fork numbers.
fn leased(forks: &[(u64, &SandboxFork)], reply: &'static str) -> Held {
    let mut held = Held::reply(reply);
    for (number, fork) in forks {
        held.leases.insert(*number, lease(fork.lease_state()));
    }
    held
}

fn maintain(world: &ForkedHome) -> ForkMaintenance {
    let maintained = world.session("admin").branches().maintain_forks();
    maintained.expect("maintenance runs")
}

fn child_of(world: &ForkedHome, parent: &SandboxFork, name: &str) -> SandboxFork {
    let session = parent.session(&world.principal("admin"), &world.scope());
    let session = session.expect("the parent is open");
    let forked = session.branches().fork_environment(ForkSpec::sandbox(name));
    forked.expect("a fork forks")
}

/// Each seed's run on a Memory Home and then on a Directory Home.
fn traced(name: &str, seeds: [u64; 2], scenario: fn(ForkedHome, &mut DstRunner, bool)) {
    for seed in seeds {
        // Memory comes first, then Directory.
        let directory = std::cell::Cell::new(false);
        on_each_medium(name, |world| {
            let on_disk = directory.replace(true);
            let medium = if on_disk { "directory" } else { "memory" };
            run(&format!("{name}_{medium}_{seed}"), seed, |runner| {
                scenario(world, runner, on_disk);
            });
        });
    }
}

/// S14 and witness 2: the parent's lease ends while its child's reader is open;
/// the reader loses nothing, and the chain is released once it closes.
fn nested_lease(world: ForkedHome, runner: &mut DstRunner, directory: bool) {
    let parent = world.fork("admin", ForkSpec::sandbox("parent").lease(LEASE));
    let parent = parent.expect("a leased fork");
    answered(runner, forked(0), leased(&[(1, &parent)], "Forked"));
    let child = child_of(&world, &parent, "child");
    answered(
        runner,
        forked(1),
        leased(&[(1, &parent), (2, &child)], "Forked"),
    );
    let admin = world.principal("admin");
    let reader = child
        .session(&admin, &world.scope())
        .expect("a reader in the child");
    volatile(runner, took("OpenLoan", 2));

    let past = 3_601 + runner.rng().below(600) as u64;
    world.time.advance(Duration::from_secs(past));
    let ended = maintain(&world);
    assert_eq!((ended.leases_ended, ended.released), (1, 0));
    let both = [(1, &parent), (2, &child)];
    answered(
        runner,
        took("ExpireForkLease", 1),
        leased(&both, "LeaseEnded"),
    );
    assert_eq!(parent.lease_state(), LeaseState::Expiring);
    assert!(
        reader.eligibility(&approve("D1")).is_ok(),
        "the reader loses nothing"
    );

    let handle = world.session("admin").branches().open_fork("child");
    let handle: SandboxFork = handle.expect("a second handle on the child");
    let discarded = handle
        .discard(&world.auth("admin"))
        .map_err(|(_, denial)| denial);
    discarded.expect("its creator discards it");
    answered(
        runner,
        took("DiscardFork", 2),
        leased(&[(1, &parent)], "Discarded"),
    );
    assert_eq!(
        maintain(&world).released,
        0,
        "the reader still holds the chain"
    );

    drop(reader);
    volatile(runner, took("CloseLoan", 2));
    drop(child);
    assert_eq!(maintain(&world).released, 2, "then the chain is released");
    // One pass releases the child, then the parent nothing holds any more.
    answered(runner, took("Reclaim", 2), Held::reply("Released"));
    answered(
        runner,
        took("Reclaim", 1),
        leased(&[(1, &parent)], "Released"),
    );
    assert_eq!(parent.lease_state(), LeaseState::Expired);
    drop(parent);
    if directory {
        let world = world.reopened();
        reopened(runner, Held::reply("Reopened"));
        let gone: Result<SandboxFork, _> = world.session("admin").branches().open_fork("parent");
        assert!(gone.is_err(), "a released fork stays released");
    }
}

/// S13b and witness 3: a promotion settles under the key the destination
/// allocated; the caller, whose reply was lost, asks again and settles nothing
/// more; the fork is discarded and, after reopening, the fate is recovered once.
fn lost_promotion(world: ForkedHome, runner: &mut DstRunner, directory: bool) {
    let fork = world.fork("admin", ForkSpec::sandbox("staging/import"));
    let fork = fork.expect("a fork");
    answered(runner, forked(0), leased(&[(1, &fork)], "Forked"));
    let inside = fork.session(&world.principal("admin"), &world.scope());
    let inside = inside.expect("the creator acts in its fork");
    let operator = 4 + runner.rng().below(4) as u64;
    assign(&inside, "carol-approves-d2", operator, "approver", "D2");
    drop(inside);
    answered(runner, took("ForkWrite", 1), Held::reply("ForkWritten"));

    let merger = world.session("hugo");
    let main = merger.branch();
    let at = merger
        .branches()
        .observe(main)
        .expect("the head")
        .revision();
    let key = merger.branches().allocate_promotion_key(&fork, main, at);
    let key = key.expect("the destination allocates a key");
    let promote = Took {
        value: 1,
        ..took("Promote", 1)
    };
    let settled = merger.branches().promote_from_fork(&fork, main, at, key);
    let settled = settled.expect("the promotion settles");
    answered(runner, promote, Held::reply("Promoted"));
    let replayed = merger.branches().promote_from_fork(&fork, main, at, key);
    assert_eq!(replayed.expect("a replay answers"), settled);
    answered(runner, promote, Held::reply("AlreadySettled"));
    drop(merger);

    let discarded = fork
        .discard(&world.auth("admin"))
        .map_err(|(_, denial)| denial);
    discarded.expect("its creator discards it");
    // Nothing reads the fork, so its discard releases it too.
    answered(runner, took("DiscardFork", 1), Held::reply("Discarded"));
    answered(runner, took("Reclaim", 1), Held::reply("Released"));
    assert_eq!(maintain(&world).released, 0, "the discard released it");
    let gone: Result<SandboxFork, _> = world
        .session("admin")
        .branches()
        .open_fork("staging/import");
    assert!(gone.is_err(), "the discarded fork is gone");

    let world = world.reopened();
    if directory {
        reopened(runner, Held::reply("Reopened"));
    }
    let recovered = world.session("hugo").branches().recover_promotion(key);
    let settled_once = PromotionFate::Settled(settled.settled_revision());
    assert_eq!(recovered.expect("the fate is recorded"), settled_once);
    let recover = Took {
        value: 1,
        ..took("RecoverPromotion", 0)
    };
    answered(runner, recover, Held::reply("AlreadySettled"));
}

#[test]
fn seeded_nested_readers_outlive_the_lease_and_release_the_chain_when_closed() {
    traced("nested_lease", [7, 19], nested_lease);
}

#[test]
fn seeded_promotions_whose_reply_was_lost_recover_once_after_discard() {
    traced("lost_promotion", [11, 29], lost_promotion);
}
