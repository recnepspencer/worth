//! A provider's groups as governance holds them: a user is a member, and
//! holds what the group was granted, while the provider's SCIM client or
//! its sign-ins' group claim gives the membership, and is one no longer
//! once both drop it. A write applies to the members a group has when it
//! lands, so one never undoes another.
use super::{enterprise_world::*, fixture::*, scim::*};
use worth_query_decl::{Ability, Rights, ScopeKey};
use worth_query_host::{Grant, GrantTarget, SnapshotRead, MAIN};
use worth_sso::*;

const TELLERS: &[u8] = b"idp:okta:group:tellers";

/// An Okta world whose SCIM client created `subs` and an empty group
/// `tellers`, whose members may enter the identity home and read its
/// revocation watermark.
fn tellers(subs: &[&str]) -> Test<(Enterprise, String)> {
    let w = Enterprise::open()?;
    w.sso.identity().publish_watermark()?;
    let token = w.scim_token(OKTA, 1)?;
    for sub in subs {
        let created = w.scim("POST", "/scim/v2/Users", &token, &user(sub, sub, true))?;
        assert_eq!(created.status, 201, "{}", created.head);
    }
    let group = r#"{"displayName":"tellers","members":[]}"#;
    assert_eq!(
        w.scim("POST", "/scim/v2/Groups", &token, group)?.status,
        201
    );
    let g = worth_query_ops::OpsHome::new(&w.identity).governance();
    let group = g.find_principal(TELLERS)?.0;
    let rights = Rights::of(&[Ability::Enter, Ability::Read]);
    for (label, target) in [
        ("tellers.branch", GrantTarget::Branch(MAIN)),
        ("tellers.scope", GrantTarget::Scope(ScopeKey::DEFAULT)),
    ] {
        w.identity.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label.as_bytes()),
                group,
                rights,
                target,
            ))
        })?;
    }
    Ok((w, token))
}

/// Whether `sub` holds what `tellers` was granted: it reads the watermark,
/// or is refused for want of a grant.
fn holds(w: &Enterprise, sub: &str) -> Test<bool> {
    let g = worth_query_ops::OpsHome::new(&w.identity).governance();
    let who = g
        .find_principal(format!("idp:okta:sub:{sub}").as_bytes())?
        .0;
    let read = (w.identity.session(who))
        .and_then(|s| s.pin())
        .and_then(|pin| pin.query(RevocationWatermark { page: 0 }));
    match read {
        Ok(page) => Ok(page.rows().len() == 1),
        Err(e) if e.refusal_kind() == worth_query_host::RefusalKind::Authz => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Changes `tellers` with the PatchOp `operation`.
fn edit(w: &Enterprise, token: &str, operation: &str) -> Test {
    let path = format!("/scim/v2/Groups/{}", hex("tellers"));
    let reply = w.scim("PATCH", &path, token, &patch(&[operation]))?;
    assert_eq!(reply.status, 204, "{operation}: {}", reply.text()?);
    Ok(())
}

fn add(sub: &str) -> String {
    format!(
        r#"{{"op":"add","path":"members","value":[{{"value":"{}"}}]}}"#,
        hex(sub)
    )
}

fn remove(sub: &str) -> String {
    format!(
        r#"{{"op":"remove","path":"members[value eq \"{}\"]"}}"#,
        hex(sub)
    )
}

/// Signs `sub` in at Okta, its token claiming `groups`.
fn sign_in(w: &Enterprise, sub: &str, groups: &str) -> Test {
    let reply = w.federate(OKTA, sub, |c| drop(c.insert("groups", groups.into())))?;
    assert_eq!(reply.status, 302, "{}", reply.head);
    Ok(())
}

#[test]
fn a_membership_stands_while_scim_or_a_sign_in_gives_it_and_ends_once_both_drop_it() -> Test {
    let (w, token) = tellers(&["00u-alice"])?;
    let alice = "00u-alice";
    assert!(!holds(&w, alice)?, "before any membership");
    edit(&w, &token, &add(alice))?;
    assert!(holds(&w, alice)?, "added by SCIM");
    edit(&w, &token, &remove(alice))?;
    assert!(!holds(&w, alice)?, "removed by SCIM");
    sign_in(&w, alice, r#"["tellers"]"#)?;
    assert!(holds(&w, alice)?, "claimed by a sign-in");
    sign_in(&w, alice, "[]")?;
    assert!(!holds(&w, alice)?, "no longer claimed");
    // Given by both, it stands while either still gives it.
    edit(&w, &token, &add(alice))?;
    sign_in(&w, alice, r#"["tellers"]"#)?;
    edit(&w, &token, &remove(alice))?;
    assert!(holds(&w, alice)?, "still claimed by sign-ins");
    edit(&w, &token, &add(alice))?;
    sign_in(&w, alice, "[]")?;
    assert!(holds(&w, alice)?, "still provisioned by SCIM");
    edit(&w, &token, &remove(alice))?;
    assert!(!holds(&w, alice)?, "dropped by both");
    Ok(())
}

#[test]
fn group_edits_change_only_the_members_they_name() -> Test {
    let (w, token) = tellers(&["00u-alice", "00u-bob", "00u-carol"])?;
    edit(&w, &token, &add("00u-alice"))?;
    edit(&w, &token, &add("00u-bob"))?;
    edit(&w, &token, &add("00u-carol"))?;
    // The filter's words in any case name the same member.
    let shouted = format!(
        r#"{{"op":"remove","path":"MEMBERS[Value EQ \"{}\"]"}}"#,
        hex("00u-bob")
    );
    edit(&w, &token, &shouted)?;
    let held: Vec<bool> = (["00u-alice", "00u-bob", "00u-carol"].iter())
        .map(|sub| holds(&w, sub))
        .collect::<Test<_>>()?;
    assert_eq!(held, [true, false, true]);
    let path = format!("/scim/v2/Groups/{}", hex("tellers"));
    let group = w.scim("GET", &path, &token, "")?;
    let text = group.text()?;
    for (sub, member) in [("00u-alice", true), ("00u-bob", false), ("00u-carol", true)] {
        assert_eq!(text.contains(&hex(sub)), member, "{sub} in {text}");
    }
    Ok(())
}

#[test]
fn a_group_without_a_name_is_refused_before_anything_is_created() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let unnamed = r#"{"displayName":"","members":[]}"#;
    // Refused again, not found to exist: the first left nothing behind.
    for _ in 0..2 {
        let reply = w.scim("POST", "/scim/v2/Groups", &token, unnamed)?;
        assert_eq!(reply.status, 400, "{}", reply.text()?);
    }
    Ok(())
}
