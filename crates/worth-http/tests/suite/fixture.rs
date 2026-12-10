//! A small ticket desk program, its home and principals, and the router
//! every suite serves. Each test opens its own home and server.

use std::sync::Arc;

use worth_http::{entity_hex, parse_entity_hex, HttpResponse, HttpRouter, WebhookRoute};
use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, ChangedKey, EntityRef,
    RebacPolicy, Scope, ScopeRows, Violation, WorthBinaryValue, WorthInvariant, WorthSchema,
};
use worth_query_host::{
    Ability, EntityId, Error as HostError, Grant, GrantTarget, Home, HomeConfig, HomeId,
    ManualClock, RamDisk, RamMedia, ReadAccess, Rights, ScopeKey, Timestamp, MAIN,
};

/// The bytes of a scanned page; downloads serve them by range.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "desk.scan")]
pub struct Scan {
    pub pages: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "desk.ticket")]
pub struct Ticket {
    pub title: BoundedString<64>,
    pub amount: i64,
    #[worth(sensitive)]
    pub scan: Option<BlobField<Scan>>,
}

/// No ticket's amount is negative: the domain refusal webhooks record.
pub struct NoNegativeAmounts;

impl WorthInvariant for NoNegativeAmounts {
    const NAME: &'static str = "desk.no_negative_amounts";
    type Entity = Ticket;

    fn prepare_scope(_: ChangedKey<'_, Ticket>) -> Scope<Ticket> {
        Scope::table()
    }

    fn check(_: &Scope<Ticket>, rows: ScopeRows<'_, Ticket>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Ticket::AMOUNT)? < 0 {
                return Err(Violation::new("a ticket amount is negative"));
            }
        }
        Ok(())
    }
}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    entities: [Ticket],
    rules: [NoNegativeAmounts],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The scope every principal but the stranger reads.
pub const SHARED: ScopeKey = ScopeKey::new(0);
/// The scope only alice holds: edits there are hidden from the viewer.
pub const PRIVATE: ScopeKey = ScopeKey::new(1);
/// The home clock's instant, in Unix microseconds.
pub const NOW: i64 = 1_700_000_000_000_000;

pub const EDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];
pub const VIEWER: &[Ability] = &[Ability::Read];

/// One home and the principals the suites act as.
pub struct World {
    pub home: Home<Desk>,
    pub clock: Arc<ManualClock>,
    pub alice: EntityId,
    pub bob: EntityId,
    pub viewer: EntityId,
    pub stranger: EntityId,
}

pub fn world() -> World {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(NOW)));
    let config = HomeConfig::new(HomeId::from_bytes([5; 16]), clock.clone());
    let (home, _) =
        Home::<Desk>::open(RamMedia::new(&RamDisk::new()), config).expect("the desk home opens");
    // Alice and bob hold the main branch itself, so they read every row
    // on it but what a deny withholds; the viewer reads the shared scope
    // through its scope grant alone.
    let alice = principal(&home, "alice", EDITOR, &[SHARED, PRIVATE], true);
    let bob = principal(&home, "bob", EDITOR, &[SHARED], true);
    let deny = home.governance().grant_id(BOB_PRIVATE_DENY);
    let denied = Grant::deny(
        deny,
        bob,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(PRIVATE),
    );
    home.governance().grant(&denied).expect("denies");
    let viewer = principal(&home, "viewer", VIEWER, &[SHARED], false);
    let stranger = principal(&home, "stranger", VIEWER, &[], false);
    World {
        home,
        clock,
        alice,
        bob,
        viewer,
        stranger,
    }
}

const BOB_PRIVATE_DENY: &[u8] = b"bob@private-deny";

/// Registers `name` holding `abilities` on `scopes`, and on the main
/// branch itself when `branch`.
pub fn principal(
    home: &Home<Desk>,
    name: &str,
    abilities: &[Ability],
    scopes: &[ScopeKey],
    branch: bool,
) -> EntityId {
    let governance = home.governance();
    let who = governance
        .register_principal(name.as_bytes())
        .expect("registers");
    let mut targets: Vec<(String, GrantTarget)> = scopes
        .iter()
        .enumerate()
        .map(|(index, scope)| (format!("{name}@scope{index}"), GrantTarget::Scope(*scope)))
        .collect();
    if branch {
        targets.push((format!("{name}@main"), GrantTarget::Branch(MAIN)));
    }
    for (label, target) in targets {
        let id = governance.grant_id(label.as_bytes());
        governance
            .grant(&Grant::allow(id, who, Rights::of(abilities), target))
            .expect("grants");
    }
    who
}

/// Lifts the deny that hides the private scope from bob.
pub fn reveal_private_to_bob(world: &World) {
    let governance = world.home.governance();
    governance
        .revoke(
            GrantTarget::Scope(PRIVATE),
            governance.grant_id(BOB_PRIVATE_DENY),
        )
        .expect("revokes");
}

/// Withdraws `name`'s grant on the main branch.
pub fn revoke_branch(world: &World, name: &str) {
    let governance = world.home.governance();
    let id = governance.grant_id(format!("{name}@main").as_bytes());
    governance
        .revoke(GrantTarget::Branch(MAIN), id)
        .expect("revokes");
}

/// The id of a ticket that existed and was deleted: absent to everyone.
pub fn absent_ticket(world: &World) -> EntityId {
    let session = world.home.session(world.alice).expect("a session");
    let (gone, _) = session
        .batch()
        .expect("a batch")
        .run(|w| w.insert(ticket("gone", 0)))
        .expect("files");
    session
        .batch()
        .expect("a batch")
        .run(|w| w.delete(gone))
        .expect("deletes");
    gone.id()
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).expect("bounded text")
}

pub fn ticket(title: &str, amount: i64) -> Ticket {
    Ticket {
        title: text(title),
        amount,
        scan: None,
    }
}

/// Parses `"<title> <amount>"`.
fn parse_ticket(body: &[u8]) -> Result<Ticket, HostError> {
    let text = std::str::from_utf8(body).unwrap_or_default();
    let (title, amount) = text.split_once(' ').unwrap_or((text, "0"));
    Ok(ticket(title, amount.parse().unwrap_or(0)))
}

/// The webhook handler: `"<title> <amount>"` files a ticket and
/// `"credit <ticket hex> <from> <to>"` moves an existing ticket's amount,
/// which is a visibility race while that ticket is not yet visible.
pub fn ledger_hook() -> WebhookRoute<Desk> {
    WebhookRoute::new(|delivery, w| {
        let text = std::str::from_utf8(delivery.body()).unwrap_or_default();
        let words: Vec<&str> = text.split(' ').collect();
        if let ["credit", id, from, to] = words.as_slice() {
            let id = EntityRef::<Ticket>::new(parse_entity_hex(id).expect("a ticket id"))?;
            w.expect_field(id, Ticket::AMOUNT, Some(from.parse().expect("an amount")))?;
            return w.set(id, Ticket::AMOUNT, to.parse::<i64>().expect("an amount"));
        }
        w.insert(parse_ticket(delivery.body())?).map(|_| ())
    })
}

/// The desk's routes: tickets read and filed, hidden filings, the live
/// stream, `hook` at `/hooks/ledger`, scan uploads and scan downloads.
pub fn router(hook: WebhookRoute<Desk>) -> HttpRouter<Desk> {
    let filed = |id: EntityId| HttpResponse::json(format!("{{\"id\":\"{}\"}}", entity_hex(id)));
    HttpRouter::new()
        .query("/tickets/{id}", |request, read| {
            let found = read.get(request.entity_ref::<Ticket>("id")?)?;
            Ok(HttpResponse::json(format!(
                "{{\"title\":\"{}\",\"amount\":{}}}",
                found.title.as_str(),
                found.amount
            )))
        })
        .expect("query route")
        .action("/tickets", move |request, w| {
            Ok(filed(w.insert(parse_ticket(request.body())?)?.id()))
        })
        .expect("action route")
        .action("/tickets/private", move |request, w| {
            Ok(filed(
                w.in_scope(PRIVATE)
                    .insert(parse_ticket(request.body())?)?
                    .id(),
            ))
        })
        .expect("private action route")
        .stream("/live")
        .expect("stream route")
        .webhook("/hooks/ledger", hook)
        .expect("webhook route")
        .uploads("/scans", move |_, w, blob| {
            let scanned = Ticket {
                title: text("scanned"),
                amount: 0,
                scan: Some(BlobField::new(blob)),
            };
            Ok(filed(w.insert(scanned)?.id()))
        })
        .expect("upload routes")
        .download::<Ticket, _>("/tickets/{id}/scan", Ticket::SCAN)
        .expect("download route")
}
