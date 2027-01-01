//! End-to-end runtime proof of schema-driven JSON decoding into field-bearing
//! `WorthAction` inputs: valid JSON decodes directly via `A::FIELDS` /
//! `A::from_slots`, unknown fields fail with 400 (`INVALID_REQUEST`) without
//! committing, and S8 twin worlds hide hidden-entity existence identically.

use std::sync::Arc;

use serde::Serialize;
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    Rights, ScopeKey, Timestamp, WorthEntity,
};
use worth_query_host::{Draft, Error as HostError, Grant, GrantTarget, HomeId, MAIN};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::bank::{caller, request, Test};
use super::paired_key;

fn step_notes(
    r: &mut worth_http::Reactor<'_, Notes>,
    id: worth_http::ConnectionId,
    input: &[u8],
) -> Test<Vec<u8>> {
    let mut out = Vec::new();
    let result = r.step(id, input, &mut out)?;
    assert_eq!(result.consumed, input.len());
    Ok(out)
}

#[derive(WorthEntity)]
#[worth(name = "schema_http.note")]
struct Note {
    label: BoundedString<32>,
    revision: u32,
    note_count: i64,
    active: bool,
    tag: Option<BoundedString<16>>,
}

#[worth_query_host::action(
    name = "schema_http.update_note",
    subject = target,
    writes(Note)
)]
fn update_note(
    d: &mut Draft<'_, Notes, UpdateNote>,
    target: EntityRef<Note>,
    label: BoundedString<32>,
    revision: u32,
    delta: i64,
    active: bool,
    tag: Option<BoundedString<16>>,
) -> Result<UpdateOut, HostError> {
    let current = d
        .get_row(target)?
        .ok_or_else(|| HostError::not_found_entity(target.id()))?;
    let next_count = current.note_count + delta;
    d.set(target, Note::LABEL, label)?;
    d.set(target, Note::REVISION, revision)?;
    d.set(target, Note::NOTE_COUNT, next_count)?;
    d.set(target, Note::ACTIVE, active)?;
    d.set(target, Note::TAG, tag)?;
    Ok(UpdateOut { revision })
}

#[worth_query_host::action(name = "schema_http.seed", writes(Note))]
fn seed(
    d: &mut Draft<'_, Notes, Seed>,
    sealed: bool,
    label: BoundedString<32>,
    note_count: i64,
    active: bool,
) -> Result<EntityRef<Note>, HostError> {
    if sealed {
        d.in_scope(SEALED);
    }
    d.insert(Note {
        label,
        revision: 1,
        note_count,
        active,
        tag: None,
    })
}

worth_program! {
    struct Notes;
    name: "schema_http",
    declare: [Note, Seed, UpdateNote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(
    Serialize,
    Clone,
    Eq,
    Ord,
    PartialEq,
    PartialOrd,
    worth_query_decl::WorthKey,
    worth_query_decl::WorthOutput,
)]
#[worth(name="schema_http.revision",version=1,life=owner)]
struct UpdateOut {
    revision: u32,
}

struct Auth;
impl worth_http::HttpAuthenticator for Auth {
    fn authenticate(
        &self,
        headers: &http::HeaderMap,
        _: Timestamp,
    ) -> Option<worth_http::AuthenticatedCaller> {
        match headers.get("authorization")?.as_bytes() {
            b"Bearer verified" => Some(caller(b"clerk")),
            _ => None,
        }
    }
}

const SEALED: ScopeKey = ScopeKey::__from_raw_storage(77);

fn build_world(
    with_hidden: bool,
) -> Test<(
    WorthHttpServer<Notes>,
    worth_query_host::Home<Notes>,
    EntityRef<Note>,
    EntityRef<Note>,
)> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(10)));
    let (home, _) = HomeBuilder::<Notes>::new(
        RamMedia::new(&RamDisk::new()),
        HomeConfig::new(
            HomeId::from_bytes([11; 16]),
            clock,
            CursorKey::new([11; 32]),
        )
        .birth_key(paired_key()?),
    )
    .open()?;
    let clerk = home.govern(|g| g.set_principal(b"clerk", true))?.0;
    let admin = home.govern(|g| g.set_principal(b"admin", true))?.0;
    let rw = Rights::of(&[Ability::Read, Ability::Write]);
    let branch_rights = Rights::of(&[Ability::Enter, Ability::Read, Ability::Commit]);
    for (label, who, rights, target) in [
        ("c-main", clerk, branch_rights, GrantTarget::Branch(MAIN)),
        ("a-main", admin, branch_rights, GrantTarget::Branch(MAIN)),
        ("c-open", clerk, rw, GrantTarget::Scope(ScopeKey::DEFAULT)),
        ("a-open", admin, rw, GrantTarget::Scope(ScopeKey::DEFAULT)),
        ("a-sealed", admin, rw, GrantTarget::Scope(SEALED)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|g| g.grant(&Grant::allow(id, who, rights, target)))?;
    }
    let admin_sess = home.session(admin)?;
    let visible = admin_sess.act(Seed {
        sealed: false,
        label: BoundedString::new("initial")?,
        note_count: 10,
        active: false,
    })?;
    let hidden = if with_hidden {
        admin_sess.act(Seed {
            sealed: true,
            label: BoundedString::new("secret")?,
            note_count: 99,
            active: true,
        })?
    } else {
        // Same deterministic entity id as the twin where hidden exists.
        build_world(true)?.3
    };
    let mut routes = WorthHttpRouter::<Notes>::new();
    routes.action::<UpdateNote>("/notes/update")?;
    let server = WorthHttpServer::new(home.clone(), routes, Auth, HttpLimits::default())?;
    Ok((server, home, visible, hidden))
}

fn encode_entity(id: EntityId) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    URL_SAFE_NO_PAD.encode(id.to_le_bytes())
}

#[test]
fn schema_driven_action_decodes_fields_rejects_unknown_keys_and_hides_twin_worlds() -> Test {
    let (server_with, home_with, visible, hidden) = build_world(true)?;
    let (server_without, _home_without, _, hidden_absent) = build_world(false)?;
    assert_eq!(hidden, hidden_absent);

    let mut reactor_with = server_with.reactor()?;
    let conn = reactor_with.connect(None)?;

    // 1. Valid multi-field JSON decodes directly into `UpdateNote` via `A::FIELDS`.
    let valid_body = format!(
        r#"{{"target":"{}","label":"updated","revision":7,"delta":5,"active":true,"tag":"v1"}}"#,
        encode_entity(visible.id())
    );
    let reply = step_notes(
        &mut reactor_with,
        conn,
        &request("POST", "/notes/update", "", &valid_body),
    )?;
    assert!(
        reply.starts_with(b"HTTP/1.1 200 "),
        "{}",
        String::from_utf8_lossy(&reply)
    );
    let row = home_with
        .session(
            home_with
                .govern(|g| Ok::<_, worth_query_host::Error>(g.principal_id(b"clerk")))?
                .0,
        )?
        .pin()?
        .row(visible)?;
    assert_eq!(row.label.as_str(), "updated");
    assert_eq!(row.revision, 7);
    assert_eq!(row.note_count, 15);
    assert!(row.active);
    assert_eq!(row.tag.as_ref().map(|t| t.as_str()), Some("v1"));

    // 2. Unknown field fails strictly with 400 and does not commit.
    let unknown_body = format!(
        r#"{{"target":"{}","label":"bad","revision":8,"delta":1,"active":false,"tag":null,"rogue":1}}"#,
        encode_entity(visible.id())
    );
    let bad_conn = reactor_with.connect(None)?;
    let bad_reply = step_notes(
        &mut reactor_with,
        bad_conn,
        &request("POST", "/notes/update", "", &unknown_body),
    )?;
    assert!(
        bad_reply.starts_with(b"HTTP/1.1 400 "),
        "{}",
        String::from_utf8_lossy(&bad_reply)
    );
    let malformed = valid_body.replace("\"revision\":7", "\"revision\":\"private-value\"");
    let conn = reactor_with.connect(None)?;
    let reply = step_notes(
        &mut reactor_with,
        conn,
        &request("POST", "/notes/update", "", &malformed),
    )?;
    let problem = String::from_utf8(reply)?;
    assert!(problem.starts_with("HTTP/1.1 400 "), "{problem}");
    assert!(problem.contains("schema_http.update_note"));
    assert!(problem.contains("\"field\":\"revision\""));
    assert!(problem.contains("unsigned 32-bit integer"));
    assert!(!problem.contains("private-value"));
    let after = home_with
        .session(
            home_with
                .govern(|g| Ok::<_, worth_query_host::Error>(g.principal_id(b"clerk")))?
                .0,
        )?
        .pin()?
        .row(visible)?;
    assert_eq!(after.revision, 7);

    // 3. S8 twin-world error hiding: targeting a hidden vs absent entity yields identical wire bytes.
    let hidden_body = format!(
        r#"{{"target":"{}","label":"probe","revision":2,"delta":1,"active":true,"tag":null}}"#,
        encode_entity(hidden.id())
    );
    let c1 = reactor_with.connect(None)?;
    let r1 = step_notes(
        &mut reactor_with,
        c1,
        &request("POST", "/notes/update", "", &hidden_body),
    )?;
    let mut reactor_without = server_without.reactor()?;
    let c2 = reactor_without.connect(None)?;
    let r2 = step_notes(
        &mut reactor_without,
        c2,
        &request("POST", "/notes/update", "", &hidden_body),
    )?;
    assert_eq!(
        r1, r2,
        "S8 twin worlds must return identical wire responses"
    );
    assert!(
        r1.starts_with(b"HTTP/1.1 404 "),
        "{}",
        String::from_utf8_lossy(&r1)
    );
    Ok(())
}
