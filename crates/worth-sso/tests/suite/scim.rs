//! SCIM 2.0 as a provider's client drives it: users created, found by
//! filter, renamed and refused when they collide; groups whose members
//! are added and removed; and the one `401` every caller but the
//! provider's own SCIM workload is given, whoever it presents as.
use super::{
    enterprise_world::*,
    fixture::*,
    front_door::status,
    sso_world::{Front, Reply},
};
use worth_query_decl::PurposeId;
use worth_query_host::PrincipalStatus;
use worth_sso::*;

const USER: &str = "urn:ietf:params:scim:schemas:core:2.0:User";

pub fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

pub fn user(sub: &str, name: &str, active: bool) -> String {
    format!(
        r#"{{"schemas":["{USER}"],"externalId":"{sub}","userName":"{name}","active":{active}}}"#
    )
}

/// A PatchOp of `operations`, each already JSON.
pub fn patch(operations: &[&str]) -> String {
    format!(
        r#"{{"schemas":["urn:ietf:params:scim:api:messages:2.0:PatchOp"],"Operations":[{}]}}"#,
        operations.join(",")
    )
}

/// A list's `filter` of `attribute eq "value"`, as a query.
fn filter(attribute: &str, value: &str) -> String {
    format!("filter={attribute}%20eq%20%22{value}%22")
}

pub fn standing(w: &Enterprise, id: &str, sub: &str) -> Test<PrincipalStatus> {
    let key = format!("idp:{id}:sub:{sub}");
    let subject = FederatedSubject::from_principal_key(key.as_bytes()).ok_or("a subject")?;
    Ok(w.sso.identity().federated_principal(&subject)?.1)
}

fn answered(reply: &Reply, status: u16) -> Test<&str> {
    assert_eq!(reply.status, status, "{}: {}", reply.head, reply.text()?);
    if status != 204 {
        assert_eq!(reply.header("Content-Type"), Some("application/scim+json"));
    }
    reply.text()
}

#[test]
fn a_provider_provisions_users_it_then_finds_renames_and_refuses_to_duplicate() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let scim = |method: &str, path: &str, body: &str| w.scim(method, path, &token, body);
    let alice = format!("/scim/v2/Users/{}", hex("00u-alice"));
    let created = scim(
        "POST",
        "/scim/v2/Users",
        &user("00u-alice", "alice@corp", true),
    )?;
    let text = answered(&created, 201)?;
    for member in [
        format!(r#""id":"{}""#, hex("00u-alice")),
        r#""externalId":"00u-alice""#.into(),
        r#""userName":"alice@corp""#.into(),
        r#""active":true"#.into(),
    ] {
        assert!(text.contains(&member), "{member} in {text}");
    }
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Active);
    assert_eq!(answered(&scim("GET", &alice, "")?, 200)?, text);
    for query in [
        filter("userName", "alice@corp"),
        filter("externalId", "00u-alice"),
    ] {
        let found = scim("GET", &format!("/scim/v2/Users?{query}"), "")?;
        assert!(
            answered(&found, 200)?.contains(r#""totalResults":1"#),
            "{query}"
        );
    }
    let none = scim(
        "GET",
        &format!("/scim/v2/Users?{}", filter("userName", "nobody")),
        "",
    )?;
    assert!(answered(&none, 200)?.contains(r#""totalResults":0"#));
    // Every user at once is refused rather than listed.
    answered(&scim("GET", "/scim/v2/Users", "")?, 400)?;
    let again = scim(
        "POST",
        "/scim/v2/Users",
        &user("00u-alice", "alice2@corp", true),
    )?;
    assert!(answered(&again, 409)?.contains(r#""scimType":"uniqueness""#));
    let taken = scim(
        "POST",
        "/scim/v2/Users",
        &user("00u-bob", "alice@corp", true),
    )?;
    answered(&taken, 409)?;
    assert_eq!(standing(&w, OKTA, "00u-bob")?, PrincipalStatus::Unknown);
    let rename = patch(&[r#"{"op":"replace","path":"userName","value":"alice@new"}"#]);
    assert!(answered(&scim("PATCH", &alice, &rename)?, 200)?.contains(r#""userName":"alice@new""#));
    // The old name is free again.
    answered(
        &scim(
            "POST",
            "/scim/v2/Users",
            &user("00u-bob", "alice@corp", true),
        )?,
        201,
    )?;
    let renamed = scim(
        "GET",
        &format!("/scim/v2/Users?{}", filter("userName", "alice@new")),
        "",
    )?;
    assert!(answered(&renamed, 200)?.contains(&hex("00u-alice")));
    // A replacement names the same user, or is refused.
    let other = user("00u-carol", "alice@new", true);
    answered(&scim("PUT", &alice, &other)?, 400)?;
    answered(
        &scim(
            "PUT",
            &format!("/scim/v2/Users/{}", hex("00u-none")),
            &user("00u-none", "n", true),
        )?,
        404,
    )?;
    answered(&scim("DELETE", &alice, "")?, 204)?;
    answered(&scim("GET", &alice, "")?, 404)?;
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Suspended);
    Ok(())
}

#[test]
fn a_write_that_leaves_active_out_never_reactivates_a_user() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let scim = |method: &str, path: &str, body: &str| w.scim(method, path, &token, body);
    let alice = format!("/scim/v2/Users/{}", hex("00u-alice"));
    let created = scim("POST", "/scim/v2/Users", &user("00u-alice", "alice", true))?;
    answered(&created, 201)?;
    let deactivate = patch(&[r#"{"op":"replace","path":"active","value":false}"#]);
    answered(&scim("PATCH", &alice, &deactivate)?, 200)?;
    let unnamed =
        r#"{"schemas":["urn:ietf:params:scim:schemas:core:2.0:User"],"userName":"alice"}"#;
    let profile = [
        (
            "PATCH",
            patch(&[r#"{"op":"replace","path":"userName","value":"alice2"}"#]),
        ),
        (
            "PATCH",
            patch(&[r#"{"op":"add","value":{"displayName":"Alice"}}"#]),
        ),
        ("PUT", unnamed.to_owned()),
    ];
    for (method, body) in profile {
        let replied = scim(method, &alice, &body)?;
        let text = answered(&replied, 200)?;
        assert!(
            text.contains(r#""active":false"#),
            "{method} {body}: {text}"
        );
        assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Suspended);
    }
    let activate = patch(&[r#"{"op":"replace","value":{"active":true}}"#]);
    answered(&scim("PATCH", &alice, &activate)?, 200)?;
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Active);
    Ok(())
}

#[test]
fn a_user_created_inactive_stands_suspended_and_its_sign_in_is_refused() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let scim = |method: &str, path: &str, body: &str| w.scim(method, path, &token, body);
    let created = scim("POST", "/scim/v2/Users", &user("00u-alice", "alice", false))?;
    assert!(answered(&created, 201)?.contains(r#""active":false"#));
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Suspended);
    // Her provider still vouches for her, yet the sign-in neither stands
    // nor activates her.
    assert_eq!(w.federate(OKTA, "00u-alice", |_| {})?.status, 401);
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Suspended);
    let alice = format!("/scim/v2/Users/{}", hex("00u-alice"));
    let activate = patch(&[r#"{"op":"replace","value":{"active":true}}"#]);
    answered(&scim("PATCH", &alice, &activate)?, 200)?;
    w.signed_in(&w.federate(OKTA, "00u-alice", |_| {})?)?;
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Active);
    Ok(())
}

#[test]
fn a_group_holds_the_members_its_provider_adds_and_loses_those_it_removes() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let scim = |method: &str, path: &str, body: &str| w.scim(method, path, &token, body);
    for sub in ["00u-alice", "00u-bob"] {
        answered(&scim("POST", "/scim/v2/Users", &user(sub, sub, true))?, 201)?;
    }
    let (alice, bob) = (hex("00u-alice"), hex("00u-bob"));
    let group = format!("/scim/v2/Groups/{}", hex("tellers"));
    let body = format!(r#"{{"displayName":"tellers","members":[{{"value":"{alice}"}}]}}"#);
    let created = answered(&scim("POST", "/scim/v2/Groups", &body)?, 201)?.to_owned();
    assert!(
        created.contains(&format!(r#""members":[{{"value":"{alice}"}}]"#)),
        "{created}"
    );
    answered(&scim("POST", "/scim/v2/Groups", &body)?, 409)?;
    let found = scim(
        "GET",
        &format!("/scim/v2/Groups?{}", filter("displayName", "tellers")),
        "",
    )?;
    assert!(answered(&found, 200)?.contains(r#""totalResults":1"#));
    let add = patch(&[&format!(
        r#"{{"op":"add","path":"members","value":[{{"value":"{bob}"}}]}}"#
    )]);
    // A PATCH answers 204; the group reads back as it now stands.
    answered(&scim("PATCH", &group, &add)?, 204)?;
    let both = answered(&scim("GET", &group, "")?, 200)?.to_owned();
    assert!(both.contains(&alice) && both.contains(&bob), "{both}");
    let remove = patch(&[&format!(
        r#"{{"op":"remove","path":"members[value eq \"{alice}\"]"}}"#
    )]);
    answered(&scim("PATCH", &group, &remove)?, 204)?;
    let left = answered(&scim("GET", &group, "")?, 200)?.to_owned();
    assert!(!left.contains(&alice) && left.contains(&bob), "{left}");
    // A member must be a user this provider provisioned.
    let stranger = patch(&[&format!(
        r#"{{"op":"add","path":"members","value":[{{"value":"{}"}}]}}"#,
        hex("00u-x")
    )]);
    answered(&scim("PATCH", &group, &stranger)?, 400)?;
    let renamed = r#"{"displayName":"vault","members":[]}"#;
    answered(&scim("PUT", &group, renamed)?, 400)?;
    let emptied = scim("PUT", &group, r#"{"displayName":"tellers","members":[]}"#)?;
    let emptied = answered(&emptied, 200)?;
    assert!(emptied.contains(r#""members":[]"#), "{emptied}");
    answered(&scim("DELETE", &group, "")?, 204)?;
    answered(&scim("GET", &group, "")?, 404)?;
    Ok(())
}

#[test]
fn only_a_providers_own_scim_client_is_answered_and_only_about_its_users() -> Test {
    let mut w = Enterprise::open()?;
    let idp = w.sso.identity().clone();
    // A client named for a provider, but holding another purpose.
    idp.register_federation(OidcProviderConfig {
        id: "corp",
        issuer: "https://corp.example.com",
        client_id: "bank",
        allowed_algs: &[InteropAlg::Es256],
        group_claim: None,
    })?;
    w.scim.push(client(&idp, "corp", PurposeId::new(7))?);
    let (okta, entra) = (w.scim_token(OKTA, 1)?, w.scim_token(ENTRA, 1)?);
    let alice = format!("/scim/v2/Users/{}", hex("00u-alice"));
    answered(
        &w.scim(
            "POST",
            "/scim/v2/Users",
            &okta,
            &user("00u-alice", "alice", true),
        )?,
        201,
    )?;
    // Entra's client reaches none of Okta's users.
    answered(&w.scim("GET", &alice, &entra, "")?, 404)?;
    let off = patch(&[r#"{"op":"replace","path":"active","value":false}"#]);
    answered(&w.scim("PATCH", &alice, &entra, &off)?, 404)?;
    answered(&w.scim("DELETE", &alice, &entra, "")?, 404)?;
    let path = format!("/scim/v2/Users?{}", filter("userName", "alice"));
    assert!(answered(&w.scim("GET", &path, &entra, "")?, 200)?.contains(r#""totalResults":0"#));
    assert_eq!(standing(&w, OKTA, "00u-alice")?, PrincipalStatus::Active);
    idp.register_subject(subject(1))?;
    let session = idp.issue_session(auth(subject(1)))?;
    let browser = session.access.clone();
    let until = worth_query_decl::Timestamp::from_unix_micros(w.now()?.unix_micros() + 30_000_000);
    let acting =
        w.scim_token_acting(OKTA, 9, Some(idp.delegate(OKTA, session.family_id, until)?))?;
    let refused = w.send("GET", &path, "", b"")?;
    assert_eq!(refused.status, 401);
    idp.revoke_workload(ENTRA)?;
    for (name, token) in [
        ("a user's own token", browser.clone()),
        ("another purpose", w.scim_token("corp", 1)?),
        ("its own client acting for a user", acting),
        ("a revoked client", entra),
        ("no token at all", "x".into()),
    ] {
        let reply = w.scim("GET", &path, &token, "")?;
        assert_eq!(reply.raw, refused.raw, "{name}");
    }
    assert!(answered(&w.scim("GET", &path, &okta, "")?, 200)?.contains(r#""totalResults":1"#));
    // A SCIM token is no token for the bank's own routes.
    let mut r = w.server.reactor()?;
    assert_eq!(status(&mut r, &okta)?, "401");
    assert_eq!(status(&mut r, &browser)?, "200");
    // Its own client's token, once that sign-in has ended.
    let verifier = idp.verifier(TokenPolicy::HybridPqOnly, SCIM_AUDIENCE);
    idp.logout(verifier.verify(&okta, w.now()?)?.session_id)?;
    assert_eq!(w.scim("GET", &path, &okta, "")?.raw, refused.raw);
    Ok(())
}

#[test]
fn a_write_naming_its_media_type_twice_is_refused() -> Test {
    let w = Enterprise::open()?;
    let token = w.scim_token(OKTA, 1)?;
    let body = user("00u-alice", "alice", true);
    let send = |types: &[&str]| {
        let mut headers = format!("Authorization: Bearer {token}\r\n");
        for media in types {
            headers.push_str(&format!("Content-Type: {media}\r\n"));
        }
        w.send("POST", "/scim/v2/Users", &headers, body.as_bytes())
    };
    // worth-http's front door refuses it before the route reads a type.
    let twice = send(&["application/scim+json", "application/scim+json"])?;
    assert_eq!(twice.status, 400, "{}", twice.head);
    answered(&send(&["application/scim+json"])?, 201)?;
    Ok(())
}
