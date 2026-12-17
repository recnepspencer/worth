//! Distinguish a stale governance read from a head or write conflict.
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_relational::{ConflictReason, Error, MAIN};

use super::fixture::{home, principal, SCOPE};

#[test]
fn every_stale_enumeration_is_a_read_conflict_even_without_a_write() {
    let home = home();
    let [who, team, org] = [1, 2, 3].map(principal);
    home.act(MAIN, |tx| {
        for id in [who, team, org] {
            tx.set_principal(id, true)?;
        }
        tx.add_member(who, team)?;
        tx.link_principals(who, team)
    })
    .unwrap();
    let target = GrantTarget::Scope(SCOPE);
    let [mut listed, mut held, mut reaching, mut groups, mut links] =
        std::array::from_fn(|_| home.begin(MAIN, None).unwrap());
    assert!(listed.list_grants(target).unwrap().is_empty());
    assert!(held.grants_held_by(org).unwrap().is_empty());
    assert!(reaching.grants_reaching(who).unwrap().is_empty());
    assert_eq!(groups.principal_groups(who).unwrap(), [team]);
    assert_eq!(links.linked_principals(who).unwrap(), [team]);
    home.act(MAIN, |tx| {
        tx.add_member(team, org)?;
        tx.link_principals(team, org)?;
        tx.grant(&Grant::allow(
            principal(4),
            org,
            Rights::of(&[Ability::Read]),
            target,
        ))
    })
    .unwrap();
    let after = home.last_lsn();
    for stale in [listed, held, reaching, groups, links] {
        assert!(matches!(
            home.commit(stale).into_result(),
            Err(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
        assert_eq!(home.last_lsn(), after);
    }
}
