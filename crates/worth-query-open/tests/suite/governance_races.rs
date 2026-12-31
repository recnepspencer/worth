//! A nested governance commit lands after the decision and before its
//! fence. No thread scheduling or timing is involved.

use worth_query_decl::{Ability, Rights};
use worth_query_host::{Error, Grant, GrantTarget, PrincipalStatus, MAIN};
use worth_query_ops::OpsGovernanceTxExt;
use worth_query_ops::OpsGovernanceWriteExt;

use super::fixture::{grant, principal, ram_home, OWNER, SCOPE, VIEWER};

const MAIN_TARGET: GrantTarget = GrantTarget::Branch(MAIN);

#[derive(Clone, Copy, Debug)]
enum Exposure {
    Direct,
    ViaNewGrant,
    ViaNewMembership,
}

#[test]
fn an_empty_grant_read_cannot_certify_isolation_after_access_arrives() {
    for exposure in [
        Exposure::Direct,
        Exposure::ViaNewGrant,
        Exposure::ViaNewMembership,
    ] {
        let home = ram_home();
        let gov = worth_query_ops::OpsHome::new(&home).governance();
        let [supplier, team, org] = ["supplier", "team", "org"].map(|name| {
            home.govern(|tx| tx.set_principal(name.as_bytes(), true))
                .unwrap()
                .0
        });
        home.govern(|tx| tx.set_member(supplier, team, true))
            .unwrap();
        let holder = match exposure {
            Exposure::Direct => supplier,
            Exposure::ViaNewGrant => {
                home.govern(|tx| tx.set_member(team, org, true)).unwrap();
                org
            }
            Exposure::ViaNewMembership => org,
        };
        let access = Grant::allow(
            worth_query_host::grant_named(b"access"),
            holder,
            Rights::of(&[Ability::Enter]),
            MAIN_TARGET,
        );
        if matches!(exposure, Exposure::ViaNewMembership) {
            home.govern(|tx| tx.grant(&access)).unwrap();
        }
        let mut seen = Vec::new();
        let mut after_race = None;
        let isolated = home
            .govern(|tx| {
                let grants = match exposure {
                    Exposure::Direct => tx.grants_held_by(supplier)?,
                    Exposure::ViaNewGrant | Exposure::ViaNewMembership => {
                        tx.grants_reaching(supplier)?
                    }
                };
                let empty = grants.is_empty();
                seen.push(grants);
                if !empty {
                    return Ok::<_, Error>(false);
                }
                if seen.len() == 1 {
                    match exposure {
                        Exposure::Direct | Exposure::ViaNewGrant => {
                            home.govern(|tx| tx.grant(&access)).map(|_| ())?
                        }
                        Exposure::ViaNewMembership => home
                            .govern(|tx| tx.set_member(team, org, true))
                            .map(|_| ())?,
                    }
                    after_race = Some(worth_query_ops::OpsHome::new(&home).media_counters());
                }
                tx.set_principal(b"certified isolated", true)?;
                Ok(true)
            })
            .map(|(answer, _)| answer)
            .unwrap();
        assert_eq!(seen, [vec![], vec![access]], "{exposure:?}");
        assert!(!isolated);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .media_counters()
                .since(&after_race.unwrap())
                .writes,
            0
        );
        assert_eq!(
            gov.find_principal(b"certified isolated").unwrap().1,
            PrincipalStatus::Unknown
        );
    }
}

#[test]
fn target_ranges_notice_both_insertion_and_revocation() {
    for target in [MAIN_TARGET, GrantTarget::Scope(SCOPE)] {
        let home = ram_home();
        let who = home
            .govern(|tx| tx.set_principal(b"reader", true))
            .unwrap()
            .0;
        let access = Grant::allow(
            worth_query_host::grant_named(b"access"),
            who,
            Rights::of(&[Ability::Read]),
            target,
        );
        for adding in [true, false] {
            let mut seen = Vec::new();
            home.govern(|tx| {
                seen.push(tx.list_grants(target)?);
                if seen.len() == 1 {
                    if adding {
                        home.govern(|tx| tx.grant(&access))?;
                    } else {
                        home.govern(|tx| tx.revoke(target, access.id()))?;
                    }
                }
                Ok::<_, Error>(())
            })
            .map(|(answer, _)| answer)
            .unwrap();
            let mut expected = [vec![], vec![access]];
            if !adding {
                expected.reverse();
            }
            assert_eq!(seen, expected);
        }
    }
}

#[test]
fn group_ranges_include_transitive_additions_and_removals() {
    let home = ram_home();
    let [who, team, org] = ["who", "team", "org"].map(|name| {
        home.govern(|tx| tx.set_principal(name.as_bytes(), true))
            .unwrap()
            .0
    });
    home.govern(|tx| tx.set_member(who, team, true)).unwrap();
    let mut both = vec![team, org];
    both.sort();
    let mut seen = Vec::new();
    home.govern(|tx| {
        seen.push(tx.principal_groups(who)?);
        match seen.len() {
            1 => home.govern(|tx| tx.set_member(team, org, true)).map(|_| ()),
            2 => home
                .govern(|tx| tx.set_member(team, org, false))
                .map(|_| ()),
            _ => Ok(()),
        }
    })
    .map(|(answer, _)| answer)
    .unwrap();
    assert_eq!(seen, [vec![team], both, vec![team]]);
}

#[test]
fn a_link_at_the_far_end_changes_the_author_component() {
    let home = ram_home();
    let [who, old, new] = ["who", "old", "new"].map(|name| {
        home.govern(|tx| tx.set_principal(name.as_bytes(), true))
            .unwrap()
            .0
    });
    home.govern(|tx| tx.link_principals(who, old)).unwrap();
    let mut seen = Vec::new();
    home.govern(|tx| {
        seen.push(tx.linked_principals(who)?);
        if seen.len() == 1 {
            home.govern(|tx| tx.link_principals(old, new))?;
        }
        Ok::<_, Error>(())
    })
    .map(|(answer, _)| answer)
    .unwrap();
    let mut both = vec![old, new];
    both.sort();
    assert_eq!(seen, [vec![old], both]);
}

#[test]
fn subject_reads_notice_replacements_and_inherited_grants_but_ignore_other_holders() {
    let home = ram_home();
    let owner = principal(&home, "owner", OWNER);
    let session = home.session(owner).unwrap();
    let subject = home
        .govern(|tx| tx.set_principal(b"subject", true))
        .unwrap()
        .0;
    grant(&home, ("entry", subject), &[], MAIN_TARGET);
    let mut seen = Vec::new();
    home.govern(|tx| {
        seen.push(tx.grants_held_by(subject)?);
        match seen.len() {
            1 => grant(&home, ("entry", subject), VIEWER, MAIN_TARGET),
            2 => {
                session.branches().create("fork")?;
            }
            3 => home
                .govern(|tx| tx.revoke(MAIN_TARGET, worth_query_host::grant_named(b"entry")))
                .map(|_| ())?,
            4 => grant(&home, ("unrelated", owner), VIEWER, MAIN_TARGET),
            _ => panic!("unrelated grant retried a subject read"),
        }
        Ok::<_, Error>(())
    })
    .map(|(answer, _)| answer)
    .unwrap();
    assert_eq!(seen.len(), 4);
    assert!(!seen[0][0].rights().contains(Ability::Read));
    assert!(seen[1][0].rights().contains(Ability::Read));
    assert_eq!(seen[2].len(), 2);
    assert_eq!(seen[3], [seen[2][1]], "only the inherited grant remains");
    assert_eq!(
        seen[2][1].target(),
        GrantTarget::Branch(session.branches().lookup("fork").unwrap())
    );
}

#[test]
fn inspection_pins_one_root_and_never_writes_the_wal() {
    let home = ram_home();
    let who = home
        .govern(|tx| tx.set_principal(b"reader", true))
        .unwrap()
        .0;
    let lsn = worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let after = home
        .govern_read(|tx| {
            assert!(tx.grants_held_by(who)?.is_empty());
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .media_counters()
                    .since(&before)
                    .write_bytes,
                0
            );
            grant(&home, ("access", who), VIEWER, MAIN_TARGET);
            let after = worth_query_ops::OpsHome::new(&home).media_counters();
            assert!(after.since(&before).write_bytes > 0);
            assert!(tx.list_grants(MAIN_TARGET)?.is_empty());
            assert!(tx.grants_reaching(who)?.is_empty());
            Ok::<_, Error>(after)
        })
        .unwrap();
    assert_eq!(
        home.govern_read(|tx| tx.list_grants(MAIN_TARGET))
            .unwrap()
            .len(),
        1
    );
    let io = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&after);
    assert_eq!((io.writes, io.write_bytes, io.syncs()), (0, 0, 0));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap(),
        lsn + 1,
        "only the racing grant advanced the WAL"
    );
}
