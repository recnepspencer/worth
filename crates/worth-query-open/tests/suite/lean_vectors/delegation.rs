//! `delegatedHome`'s two vectors run through production: Bob's grant,
//! delegated from Alice's delegable one, opens `row59` while Alice is
//! active and nothing once she is deactivated.

use super::super::fixture::{principal, text, InsertPart};
use super::{config, entrant, open_on, Cad, Part, EDITOR, SCOPE, VIEWER};
use super::{definition, items, numbers, statement, vector, POSTURE};
use super::{Acted, EntityId, EntityRef, Grant, GrantTarget, Home, RamDisk, RamMedia, Rights, Run};
use worth_query_host::SnapshotRead;

/// The `(id, scope)` `delegatedHome` installs holding `name` under.
fn placed(name: &str) -> (u64, u64) {
    let home = definition(POSTURE, "delegatedHome");
    let at = home
        .find(&format!("some {name}"))
        .expect("a placed holding");
    let clause = &home[home[..at].rfind("if i =").expect("a grant clause")..at];
    (numbers(clause)[0], numbers(clause)[1])
}

/// The `Holding` literal `name` as `(subject, delegable, parent)`, after
/// checking it is an allow with no window, as both of `delegatedHome`'s are.
fn holding(name: &str) -> (u64, bool, Option<u64>) {
    let literal = definition(POSTURE, name);
    let fields = items(literal);
    assert_eq!(fields.len(), 6, "{literal}");
    assert_eq!((fields[1], fields[3], fields[4]), ("true", "none", "none"));
    let parent = numbers(fields[5]).first().copied();
    (numbers(fields[0])[0], fields[2] == "true", parent)
}

/// A home holding `row59` on the shared scope, Alice's delegable grant
/// and Bob's grant delegated from it, each `(subject, grant id)` and each
/// of `VIEWER`; with Alice's and Bob's principals and Bob's grant.
fn delegated_home(
    alice: (u64, u64),
    bob: (u64, u64),
) -> (Home<Cad>, EntityRef<Part>, [EntityId; 2], Grant) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let viewer = |(subject, grant): (u64, u64)| {
        let who = entrant(&home, &format!("subject {subject}"));
        let id = worth_query_host::grant_named(format!("grant {grant}").as_bytes());
        Grant::allow(id, who, Rights::of(VIEWER), GrantTarget::Scope(SCOPE))
    };
    let lent = viewer(alice).delegable();
    home.govern(|tx| tx.grant(&lent)).unwrap();
    let held = viewer(bob).delegated_from(lent.id());
    home.govern(|tx| tx.grant(&held)).unwrap();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let row = editor
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("row59"),
            x: 5,
            y: 9,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    (home, row, [lent.subject(), held.subject()], held)
}

#[test]
fn a_delegated_grant_decides_as_delegated_home_states_while_its_grantor_stands_or_not() {
    let (alice, alices) = (holding("aliceDelegates"), placed("aliceDelegates"));
    let (bob, bobs) = (holding("bobDelegated"), placed("bobDelegated"));
    assert!(alice.1 && alice.2.is_none() && alices.1 == bobs.1);
    assert_eq!(
        bob.2,
        Some(alices.0),
        "bob's grant is delegated from alice's"
    );
    let home = definition(POSTURE, "delegatedHome");
    let active = &home[home.find("active :=").expect("standing")..];
    let toggled = numbers(&active[..active.find("then").expect("a test")]);
    assert_eq!(toggled, [alice.0], "alice's standing is the one varied");
    let (home, row, [alice_id, bob_id], held) =
        delegated_home((alice.0, alices.0), (bob.0, bobs.0));
    let bob_session = home.session(bob_id).unwrap();
    for (standing, decided) in [
        ("true", "delegation_allowed_while_grantor_active"),
        ("false", "delegation_withheld_once_grantor_suspended"),
    ] {
        let stated = statement(POSTURE, decided);
        let fixture = format!("(delegatedHome {standing}) noEdges {} 0 row59", bob.0);
        assert!(stated.contains(&fixture), "{stated}");
        if standing == "false" {
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .deactivate_principal(alice_id)
                .unwrap();
        }
        let opens = match vector(POSTURE, decided) {
            ".allowed" => true,
            ".withheld" => false,
            other => panic!("{decided} decides {other}"),
        };
        assert_eq!(bob_session.pin().unwrap().exists(row).unwrap(), opens);
        let stands = worth_query_ops::OpsHome::new(&home)
            .governance()
            .grant_stands(held.target(), held.id(), None);
        assert_eq!(stands.unwrap(), opens, "{decided}");
    }
}
