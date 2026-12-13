//! Applying the archive's later withdrawals only ever takes access away
//! from the point: no rewrite, membership or lifted denial opens anything.

use worth_authz::{Ability, Grant, GrantTarget, Hop, PathRule, RebacPolicy, RelationKind, Rights};
use worth_home::{Home, LaterAuthority, LaterRevocations, Restored};
use worth_id::EntityId;
use worth_relational::{Error, Tx, MAIN};
use worth_store::RamDisk;

use super::{change, deny, grant_id, Archived};
use crate::suite::fixture::{self, admit, labelled, LINK, SCOPE};

const ROWS: GrantTarget = GrantTarget::Scope(SCOPE);

/// A home holding one row, a reader of it and two groups nobody is in.
struct Office {
    home: Home,
    policy: RebacPolicy,
    row: EntityId,
    reader: EntityId,
    inner: EntityId,
    outer: EntityId,
}

/// What restoring the point does, having refused and having applied.
struct Outcome {
    found: LaterRevocations,
    refused: Option<Home>,
    applied: Option<Home>,
}

impl Office {
    fn under(policy: RebacPolicy) -> Self {
        let schema = fixture::schema_under(policy.clone());
        let home = fixture::open(&RamDisk::new(), schema, &fixture::clock());
        let [row, reader, inner, outer] =
            ["row", "reader", "inner", "outer"].map(|name| labelled(&home, name, 1));
        admit(&home, reader, SCOPE, &[Ability::Read]);
        Self {
            home,
            policy,
            row,
            reader,
            inner,
            outer,
        }
    }

    fn new() -> Self {
        Self::under(RebacPolicy::new())
    }

    /// Restores the state `before` leaves once `after` has followed it.
    fn restored(
        &self,
        before: impl Fn(&mut Tx) -> Result<(), Error>,
        after: impl Fn(&mut Tx) -> Result<(), Error>,
    ) -> Outcome {
        change(&self.home, before);
        let mut archived = Archived::under(&self.home, self.policy.clone());
        change(&self.home, after);
        let chain = archived.through_now(&self.home);
        let found = archived.inspect(&chain, archived.base.cut.through);
        let publish = |later| match archived.restore(&chain, &RamDisk::new(), later) {
            Restored::Child(child, report) => {
                assert_eq!(report, found);
                Some(*child)
            }
            Restored::RevokedLater(report) => {
                assert_eq!(*report, found);
                None
            }
        };
        Outcome {
            found: found.later_revocations,
            refused: publish(LaterAuthority::Refuse),
            applied: publish(LaterAuthority::Apply),
        }
    }

    fn may(&self, home: &Home, ability: Ability) -> bool {
        let view = home.view(MAIN, self.reader, None).unwrap();
        view.permits(ability, GrantTarget::Entity(self.row))
            .unwrap()
    }
}

fn allow(slot: u64, to: EntityId, abilities: &[Ability]) -> Grant {
    Grant::allow(grant_id(slot), to, Rights::of(abilities), ROWS)
}

#[test]
fn an_allow_widened_since_is_no_withdrawal_and_stays_as_the_point_had_it() {
    let office = Office::new();
    let reader = office.reader;
    let outcome = office.restored(
        |tx| tx.grant(&allow(1, reader, &[Ability::Read])),
        |tx| tx.grant(&allow(1, reader, &[Ability::Read, Ability::Write])),
    );
    assert!(outcome.found.is_empty());
    assert!(office.may(&office.home, Ability::Write));
    for child in [outcome.refused, outcome.applied] {
        let child = child.expect("nothing was withdrawn");
        assert!(office.may(&child, Ability::Read));
        assert!(!office.may(&child, Ability::Write));
    }
}

#[test]
fn a_rewritten_allow_opens_only_what_both_versions_do() {
    let office = Office::new();
    let reader = office.reader;
    let outcome = office.restored(
        |tx| tx.grant(&allow(1, reader, &[Ability::Write, Ability::Merge])),
        |tx| tx.grant(&allow(1, reader, &[Ability::Merge, Ability::Approve])),
    );
    assert_eq!((outcome.found.grants, outcome.found.inapplicable), (1, 0));
    assert!(outcome.refused.is_none());
    let child = outcome.applied.unwrap();
    let held = [Ability::Write, Ability::Merge, Ability::Approve]
        .map(|ability| office.may(&child, ability));
    assert_eq!(held, [false, true, false]);
}

#[test]
fn a_denial_elsewhere_never_brings_a_later_membership_to_the_child() {
    let office = Office::new();
    let (reader, admins, stranger) = (office.reader, office.inner, office.outer);
    let outcome = office.restored(
        |tx| {
            tx.grant(&allow(1, admins, &[Ability::Write]))?;
            tx.grant(&deny(2, stranger, ROWS))
        },
        |tx| tx.add_member(reader, admins),
    );
    assert!(office.may(&office.home, Ability::Write));
    assert!(outcome.found.is_empty());
    for child in [outcome.refused, outcome.applied] {
        assert!(!office.may(&child.unwrap(), Ability::Write));
    }
}

#[test]
fn leaving_a_denied_group_never_lifts_the_points_denial() {
    let left = |group_allows: bool| {
        let office = Office::new();
        let (reader, group) = (office.reader, office.inner);
        let outcome = office.restored(
            |tx| {
                tx.grant(&deny(1, group, ROWS))?;
                if group_allows {
                    tx.grant(&allow(2, group, &[Ability::Write]))?;
                }
                tx.add_member(reader, group)
            },
            |tx| tx.remove_member(reader, group),
        );
        assert!(office.may(&office.home, Ability::Read));
        (office, outcome)
    };
    let (office, outcome) = left(false);
    assert!(outcome.found.is_empty());
    for child in [outcome.refused, outcome.applied] {
        assert!(!office.may(&child.unwrap(), Ability::Read));
    }
    // One row carries the allow that was lost and the denial that must stay.
    let (_, outcome) = left(true);
    assert_eq!(outcome.found.memberships, 1);
    assert_eq!(outcome.found.inapplicable, 1);
    assert!(outcome.refused.is_none() && outcome.applied.is_none());
}

#[test]
fn a_denial_rewritten_since_withholds_what_either_version_does() {
    let writes = [Ability::Write, Ability::Merge, Ability::Approve];
    let rewritten = |to: Ability| {
        let office = Office::new();
        let reader = office.reader;
        let denied =
            |abilities: &[Ability]| Grant::deny(grant_id(2), reader, Rights::of(abilities), ROWS);
        let outcome = office.restored(
            |tx| {
                tx.grant(&allow(1, reader, &writes))?;
                tx.grant(&denied(&[Ability::Write, Ability::Merge]))
            },
            |tx| tx.grant(&denied(&[to])),
        );
        assert!(office.may(&office.home, Ability::Merge));
        let held = |child: Option<Home>| {
            child.map(|child| writes.map(|ability| office.may(&child, ability)))
        };
        (outcome.found, held(outcome.refused), held(outcome.applied))
    };
    let (found, refused, applied) = rewritten(Ability::Write);
    assert!(found.is_empty());
    assert_eq!((refused, applied), (Some([false, false, true]), refused));
    let (found, refused, applied) = rewritten(Ability::Approve);
    assert_eq!((found.grants, found.inapplicable), (1, 0));
    assert_eq!((refused, applied), (None, Some([false; 3])));
}

#[test]
fn a_denial_moved_to_another_subject_is_inapplicable() {
    let office = Office::new();
    let (reader, other) = (office.reader, office.inner);
    let outcome = office.restored(
        |tx| tx.grant(&deny(1, other, ROWS)),
        |tx| tx.grant(&deny(1, reader, ROWS)),
    );
    // One row cannot deny both, and dropping either would open access.
    assert_eq!((outcome.found.grants, outcome.found.inapplicable), (1, 1));
    assert!(outcome.refused.is_none() && outcome.applied.is_none());
}

#[test]
fn a_denial_added_since_reaches_members_who_joined_since() {
    for group_allows in [false, true] {
        let office = Office::new();
        let (reader, inner, outer) = (office.reader, office.inner, office.outer);
        let outcome = office.restored(
            |tx| match group_allows {
                true => tx.grant(&allow(1, inner, &[Ability::Write])),
                false => Ok(()),
            },
            |tx| {
                tx.grant(&deny(2, outer, ROWS))?;
                tx.add_member(inner, outer)?;
                tx.add_member(reader, inner)
            },
        );
        assert!(!office.may(&office.home, Ability::Read));
        assert_eq!((outcome.found.grants, outcome.found.memberships), (1, 2));
        assert!(outcome.refused.is_none());
        // Joining a group the point allows something would open that too.
        assert_eq!(outcome.found.inapplicable, u64::from(group_allows));
        assert_eq!(outcome.applied.is_none(), group_allows);
        if let Some(child) = outcome.applied {
            assert!(!office.may(&child, Ability::Read));
        }
    }
}

#[test]
fn joining_a_group_a_rule_withholds_from_counts_without_any_denying_grant() {
    let reads = Rights::of(&[Ability::Read]);
    let link = RelationKind::new(LINK);
    for policy in [
        RebacPolicy::new().deny_on_relation(link, reads),
        RebacPolicy::new().path(PathRule::deny(reads).hop(Hop::out(link))),
    ] {
        let office = Office::under(policy);
        let (row, reader, group) = (office.row, office.reader, office.inner);
        let outcome = office.restored(
            |tx| tx.relate(LINK, row, group),
            |tx| tx.add_member(reader, group),
        );
        assert!(!office.may(&office.home, Ability::Read));
        assert_eq!(outcome.found.memberships, 1);
        assert_eq!(outcome.found.inapplicable, 0);
        assert!(outcome.refused.is_none());
        assert!(!office.may(&outcome.applied.unwrap(), Ability::Read));
    }
}

#[test]
fn leaving_a_group_a_rule_allows_counts_without_any_allowing_grant() {
    let writes = Rights::of(&[Ability::Write]);
    let rule = PathRule::allow(writes).hop(Hop::out(RelationKind::new(LINK)));
    let office = Office::under(RebacPolicy::new().path(rule));
    let (row, reader, group) = (office.row, office.reader, office.inner);
    let outcome = office.restored(
        |tx| {
            tx.relate(LINK, row, group)?;
            tx.add_member(reader, group)
        },
        |tx| tx.remove_member(reader, group),
    );
    assert_eq!(
        (outcome.found.memberships, outcome.found.inapplicable),
        (1, 0)
    );
    assert!(outcome.refused.is_none());
    let child = outcome.applied.unwrap();
    assert!(office.may(&child, Ability::Read) && !office.may(&child, Ability::Write));
}

#[test]
fn a_changed_delegated_allow_never_reopens_a_chain_broken_at_the_point() {
    let office = Office::new();
    let (reader, holder) = (office.reader, office.inner);
    let delegated = |abilities| allow(2, reader, abilities).delegated_from(grant_id(1));
    let outcome = office.restored(
        |tx| {
            tx.grant(&allow(1, holder, &[Ability::Write]).delegable())?;
            // Wider than its parent, so it opens nothing.
            tx.grant(&delegated(&[Ability::Write, Ability::Merge]))
        },
        |tx| tx.grant(&delegated(&[Ability::Write])),
    );
    assert!(office.may(&office.home, Ability::Write));
    assert_eq!((outcome.found.grants, outcome.found.inapplicable), (1, 0));
    assert!(!office.may(&outcome.applied.unwrap(), Ability::Write));
}
