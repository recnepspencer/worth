//! Whether a grant stands is the authorizer's answer at the home's clock:
//! its window, its subject's standing, and every link of its parent chain,
//! each grantor's standing included, decide it together.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{Ability, EntityId, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget, Home};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::fixture::org::{staff, Org, TEAM_A, TEAM_B};
use super::fixture::{clock, HOME};

const TTL: Duration = Duration::from_secs(10);
const ON_A: GrantTarget = GrantTarget::Scope(TEAM_A);

struct Plane {
    home: Home<Org>,
    time: Arc<ManualClock>,
    ada: EntityId,
    bob: EntityId,
}

impl Plane {
    fn open() -> Self {
        let time = clock();
        let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([3; 32]));
        let home = worth_query_open::HomeBuilder::new(RamMedia::new(&RamDisk::new()), config)
            .provide(super::fixture::org::OrgHooks::default())
            .open()
            .unwrap()
            .0;
        let (ada, bob) = (staff(&home, "ada", &[]), staff(&home, "bob", &[]));
        Self {
            home,
            time,
            ada,
            bob,
        }
    }

    fn grant(&self, label: &str, who: EntityId, shape: impl FnOnce(Grant) -> Grant) -> Grant {
        let id = worth_query_host::grant_named(label.as_bytes());
        let rights = Rights::of(&[Ability::Read, Ability::Write]);
        let grant = shape(Grant::allow(id, who, rights, ON_A));
        self.home.govern(|tx| tx.grant(&grant)).unwrap();
        grant
    }

    fn stands(&self, grant: &Grant) -> bool {
        worth_query_ops::OpsHome::new(&self.home)
            .governance()
            .grant_stands(grant.target(), grant.id(), None)
            .unwrap()
    }

    fn after(&self, by: Duration) -> Timestamp {
        let now = self.home.clock().unwrap();
        now.checked_add_elapsed(by).unwrap()
    }
}

#[test]
fn a_direct_grant_stands_only_while_present_live_and_held_by_an_active_subject() {
    let p = Plane::open();
    let governance = worth_query_ops::OpsHome::new(&p.home).governance();
    let absent = worth_query_host::grant_named(b"never installed");
    assert!(!governance.grant_stands(ON_A, absent, None).unwrap());
    let direct = p.grant("ada@a", p.ada, |g| g);
    assert!(p.stands(&direct));
    assert!(!governance
        .grant_stands(GrantTarget::Scope(TEAM_B), direct.id(), None)
        .unwrap());
    governance.deactivate_principal(p.ada).unwrap();
    assert!(!p.stands(&direct), "a suspended subject holds nothing");
    p.home.govern(|tx| tx.set_principal(b"ada", true)).unwrap();
    assert!(p.stands(&direct));
    p.home.govern(|tx| tx.revoke(ON_A, direct.id())).unwrap();
    assert!(!p.stands(&direct), "a revoked grant does not stand");
}

#[test]
fn a_grant_stands_only_inside_its_window() {
    let p = Plane::open();
    let (opens, closes) = (p.after(TTL), p.after(TTL * 2));
    let windowed = p.grant("ada@a", p.ada, |g| g.starting_at(opens).expiring_at(closes));
    assert!(!p.stands(&windowed), "not yet open");
    p.time.advance(TTL).unwrap();
    assert!(p.stands(&windowed), "open at its start");
    p.time.advance(TTL).unwrap();
    assert!(!p.stands(&windowed), "lapsed at its expiry");
}

#[test]
fn a_delegated_grant_stands_only_while_its_grantor_is_active() {
    let p = Plane::open();
    let governance = worth_query_ops::OpsHome::new(&p.home).governance();
    let parent = p.grant("ada@a", p.ada, Grant::delegable);
    let lent = p.grant("bob@a", p.bob, |g| g.delegated_from(parent.id()));
    assert!(p.stands(&lent));
    governance.deactivate_principal(p.ada).unwrap();
    assert!(
        !p.stands(&lent),
        "a deactivated grantor lends nothing, though bob stays active"
    );
    p.home.govern(|tx| tx.set_principal(b"ada", true)).unwrap();
    assert!(
        p.stands(&lent),
        "reactivating the grantor restores the loan"
    );
    p.home.govern(|tx| tx.revoke(ON_A, parent.id())).unwrap();
    assert!(!p.stands(&lent), "a revoked parent withdraws the loan");
}

#[test]
fn a_delegated_grant_lapses_with_its_parent_or_its_parents_delegability() {
    let p = Plane::open();
    let until = p.after(TTL);
    let parent = p.grant("ada@a", p.ada, |g| g.delegable().expiring_at(until));
    let lent = p.grant("bob@a", p.bob, |g| {
        g.delegated_from(parent.id()).expiring_at(until)
    });
    assert!(p.stands(&lent));
    p.time.advance(TTL).unwrap();
    assert!(!p.stands(&parent) && !p.stands(&lent));
    // A parent that can no longer be delegated from withdraws the loan
    // even while both windows hold.
    let p = Plane::open();
    let parent = p.grant("ada@a", p.ada, Grant::delegable);
    let lent = p.grant("bob@a", p.bob, |g| g.delegated_from(parent.id()));
    assert!(p.stands(&lent));
    p.grant("ada@a", p.ada, |g| g);
    assert!(!p.stands(&lent));
}

#[test]
fn a_deny_grant_does_not_stand() {
    let p = Plane::open();
    let rights = Rights::of(&[Ability::Read]);
    let deny_id = worth_query_host::grant_named(b"deny-only");
    let deny = Grant::deny(deny_id, p.bob, rights, ON_A);
    p.home.govern(|tx| tx.grant(&deny)).unwrap();
    assert!(
        !p.stands(&deny),
        "a deny grant withholds rather than grants"
    );

    // Replacing an allow under the same id with a deny withdraws standing.
    let allowed = p.grant("replaced", p.bob, |g| g);
    assert!(p.stands(&allowed));
    let replaced = Grant::deny(allowed.id(), p.bob, rights, ON_A);
    p.home.govern(|tx| tx.grant(&replaced)).unwrap();
    assert!(!p.stands(&replaced));
}

#[test]
fn a_multi_hop_delegated_grant_lapses_when_its_grandparent_is_deactivated() {
    let p = Plane::open();
    let carol = staff(&p.home, "carol", &[]);
    let governance = worth_query_ops::OpsHome::new(&p.home).governance();
    let root = p.grant("ada@a", p.ada, Grant::delegable);
    let mid = p.grant("bob@a", p.bob, |g| g.delegable().delegated_from(root.id()));
    let leaf = p.grant("carol@a", carol, |g| g.delegated_from(mid.id()));
    assert!(p.stands(&leaf));
    governance.deactivate_principal(p.ada).unwrap();
    assert!(!p.stands(&mid));
    assert!(
        !p.stands(&leaf),
        "deactivating the grandparent withdraws the entire chain"
    );
    p.home.govern(|tx| tx.set_principal(b"ada", true)).unwrap();
    assert!(p.stands(&leaf));
}
