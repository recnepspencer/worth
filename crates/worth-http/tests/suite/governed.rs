//! A distinct reviewer approves the exact quantity on the current revision.
//! Each request constructs its own server, sharing only the durable home.
use super::bank::{self, Auth, Test};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use serde_json::{json, Value};
use std::{num::NonZeroU8, sync::Arc};
use worth_http::{HttpLimits, WorthHttpServer};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthAbilities, WorthAction, WorthEntity,
};
use worth_query_host::{
    grant_named, Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, MAIN,
};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "stock.role")]
pub enum Role {
    Reviewer,
}
const RULE: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Role::Reviewer.ability(),
    distinct_from_authors: true,
};
#[worth_query_decl::entity(name = "stock.item", edits(insert, set(quantity), delete))]
pub struct Item {
    revision: u32,
    quantity: u32,
}
#[derive(WorthEntity, Clone, Eq, PartialEq)]
#[worth(binary, name = "stock.basis")]
pub struct Basis {
    revision: u32,
}
#[worth_query_host::read(program=Warehouse,name="stock.revision")]
pub fn revision(
    reads: &worth_query_host::Reads,
    item: worth_query_decl::EntityRef<Item>,
) -> worth_query_host::Answer<Basis> {
    let revision = reads
        .field(item, Item::REVISION)?
        .present()
        .ok_or_else(|| worth_query_host::Error::not_found_entity(item.id()))?;
    Ok(Basis { revision })
}
#[worth_query_decl::question(name="stock.count",question=EntityRef<Item>,output=u32,memo(Item::QUANTITY))]
pub struct Count;

#[derive(WorthEntity, Clone, Eq, PartialEq)]
#[worth(binary, name = "stock.level")]
pub struct Level {
    quantity: u32,
}

#[worth_query_host::read(program=Warehouse,name="stock.inventory")]
pub fn inventory(
    reads: &worth_query_host::Reads,
    item: EntityRef<Item>,
) -> worth_query_host::Answer<Level> {
    Ok(Level {
        quantity: reads.current::<Count>(&item)?,
    })
}

#[derive(WorthAction)]
#[worth(name="stock.release",subject=item,writes(Item::QUANTITY,Item::REVISION),quorum(RULE,reviewing=revision))]
pub struct Release {
    item: EntityRef<Item>,
    quantity: u32,
}
impl InstalledAction<Warehouse> for Release {
    type Made = ();
    type Refusal = Error;
    fn apply(d: &mut Draft<'_, Warehouse, Self>, input: Self, _: &()) -> Result<(), Error> {
        d.set(input.item, Item::REVISION, 4)?;
        d.set(input.item, Item::QUANTITY, input.quantity)
    }
}
#[worth_query_host::action(name = "stock.create", writes(Item))]
pub fn create(d: &mut Draft<'_, Warehouse, Create>) -> Result<EntityRef<Item>, Error> {
    d.insert(Item {
        revision: 3,
        quantity: 0,
    })
}
#[worth_query_decl::listing(name="stock.old_items",from=Item,ability=Read,order_by(revision),select(revision))]
pub struct OldItems {
    #[worth(on=revision,wire="revision")]
    version: u32,
}

#[worth_query_decl::listing(name="stock.items",from=Item,ability=Read,order_by(revision))]
pub struct Items {
    #[worth(on=revision,wire="revision")]
    version: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::ProducerRefusal)]
#[worth(name = "stock.excess")]
pub enum Excess {
    #[worth(say = "stock exceeds capacity")]
    Capacity,
}
#[derive(worth_query_decl::WorthProducer)]
#[worth(name="stock.check",subject=Item,output=u32,refusal=Excess,reads(Item::QUANTITY))]
pub struct Check;
#[derive(
    serde::Serialize,
    Clone,
    Eq,
    Ord,
    PartialEq,
    PartialOrd,
    worth_query_decl::WorthKey,
    worth_query_decl::WorthOutput,
)]
#[worth(name="stock.count_key",version=1,life=owner)]
pub struct Receipt {
    #[serde(serialize_with = "note_text")]
    note: Option<worth_query_decl::BoundedString<16>>,
}
fn note_text<S: serde::Serializer>(
    value: &Option<worth_query_decl::BoundedString<16>>,
    s: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&value.as_ref().map(|v| v.as_str()), s)
}
#[worth_query_host::action(name="stock.recount",subject=item,writes(Item::QUANTITY))]
pub fn recount(
    d: &mut Draft<'_, Warehouse, Recount>,
    item: EntityRef<Item>,
    quantity: u32,
) -> Result<Receipt, Error> {
    d.set(item, Item::QUANTITY, quantity)?;
    Ok(Receipt {
        note: (quantity > 0)
            .then(|| worth_query_decl::BoundedString::new("counted"))
            .transpose()?,
    })
}

#[worth_query_host::action(name="stock.adjust",basis=reviewed,subject=item,writes(Item::QUANTITY))]
pub fn adjust(
    d: &mut Draft<'_, Warehouse, Adjust>,
    item: EntityRef<Item>,
    quantity: u32,
) -> Result<(), Error> {
    d.set(item, Item::QUANTITY, quantity)
}

worth_program! {
    pub struct Warehouse;
    name:"warehouse",
    declare:[Revision,Inventory,Count,Item,OldItems,Lot,Lots,Role,Create,Release,Items,Recount,Adjust,Check,NarrowWire],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    expose Dispatch at "/v1" {
        watch Revision => "items/{item}/revision",
        watch Inventory => "items/{item}/inventory",
        read Items => "revisions/{revision}",
        act NewItem => "new",
        act EditItem => "update/{target}",
        act DeleteItem => "remove/{target}",
        act Adjust => "items/{item}/adjust",
        act Recount => "items/{item}/recount",
        act Release => "items/{item}/release",
    }
}

fn post(home: &Home<Warehouse>, path: &str, who: &str, body: &Value, status: u16) -> Test<Value> {
    let request = String::from_utf8(bank::request(
        "POST",
        path,
        "Content-Type: application/json\r\n",
        &body.to_string(),
    ))?
    .replace("Bearer verified", &format!("Bearer {who}"));
    let text = exchange(home, request.as_bytes(), status)?;
    Ok(serde_json::from_str(
        text.split_once("\r\n\r\n").ok_or("body")?.1,
    )?)
}

fn exchange(home: &Home<Warehouse>, request: &[u8], status: u16) -> Test<String> {
    let door = WorthHttpServer::new(
        home.clone(),
        Dispatch::router()?,
        Auth,
        HttpLimits::default(),
    )?;
    let mut r = door.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    r.step(id, request, &mut out)?;
    let text = String::from_utf8(out)?;
    assert!(text.starts_with(&format!("HTTP/1.1 {status} ")), "{text}");
    Ok(text)
}

fn review(home: &Home<Warehouse>) -> Test<String> {
    let page = exchange(home, &bank::request("GET", "/v1/revisions/3", "", ""), 200)?;
    Ok(page
        .lines()
        .find_map(|s| s.strip_prefix("ETag: "))
        .ok_or("ETag")?
        .to_owned())
}

fn adjustment(item: EntityRef<Item>, tag: &str, key: &str, quantity: u32) -> Vec<u8> {
    bank::request(
        "POST",
        &format!("/v1/items/{}/adjust", BASE.encode(item.id().to_le_bytes())),
        &format!("Content-Type: application/json\r\nIf-Match: {tag}\r\n{key}"),
        &json!({"quantity":quantity}).to_string(),
    )
}

#[test]
fn reviewed_retry_replays_the_receipt_after_the_commit_moves_the_head() -> Test {
    let (home, item, author) = warehouse()?;
    let tag = review(&home)?;
    let key = "Idempotency-Key: count-1\r\n";
    let request = adjustment(item, &tag, key, 10);
    assert!(exchange(&home, &request, 200)?.contains(r#""outcome":"Executed""#));
    let session = home.session(author)?;
    let committed = session.review_position()?;
    assert_ne!(tag, review(&home)?);
    assert!(exchange(&home, &request, 200)?.contains(r#""outcome":"Executed""#));
    assert_eq!(session.review_position()?, committed);
    exchange(&home, &adjustment(item, &tag, key, 20), 409)?;
    exchange(&home, &adjustment(item, &review(&home)?, key, 10), 409)?;
    assert_eq!(session.pin()?.view(item)?.quantity, 10);
    Ok(())
}

#[test]
fn first_execution_requires_a_query_and_fences_the_sampled_position_even_without_a_key() -> Test {
    use worth_query_host::{IdempotencyKey, QueryCondition};
    let (home, item, author) = warehouse()?;
    let session = home.session(author)?;
    let position = session.review_position()?;
    let adjust = session.plan((&position, Adjust { item, quantity: 30 }))?;
    assert!(session.execute(&adjust, None).is_err());
    session.act(Create {})?;
    for keyed in [false, true] {
        let guard = QueryCondition::new(|| Ok(Items { version: 3 }), None, None, |_| Ok(true));
        let run = adjust.clone().require_query(guard);
        let run = if keyed {
            run.keyed(IdempotencyKey::unbounded([23; 32]))
        } else {
            run
        };
        assert!(matches!(session.execute(&run,None), Err(e) if e.is_lost_race()));
    }
    assert_eq!(session.pin()?.view(item)?.quantity, 0);
    Ok(())
}

#[test]
fn keyless_review_executes_again_when_disclosed_content_returns() -> Test {
    let (home, item, author) = warehouse()?;
    let path = format!("/v1/items/{}/recount", BASE.encode(item.id().to_le_bytes()));
    post(&home, &path, "verified", &json!({"quantity":10}), 200)?;
    let original = review(&home)?;
    let session = home.session(author)?;
    for quantity in [20, 10, 20] {
        let tag = review(&home)?;
        assert_eq!(tag == original, quantity == 20);
        let response = exchange(&home, &adjustment(item, &tag, "", quantity), 200)?;
        assert!(response.contains(r#""outcome":"Executed""#), "{response}");
        assert_eq!(session.pin()?.view(item)?.quantity, quantity);
    }
    Ok(())
}

#[test]
fn optional_result_is_a_required_nullable_field_on_the_wire() -> Test {
    let (home, item, author) = warehouse()?;
    let path = format!("/v1/items/{}/recount", BASE.encode(item.id().to_le_bytes()));
    for (quantity, note) in [(10, json!("counted")), (0, Value::Null)] {
        let response = post(&home, &path, "verified", &json!({"quantity":quantity}), 200)?;
        assert_eq!(
            response,
            json!({"outcome":"Executed","result":{"note":note}})
        );
        assert_eq!(home.session(author)?.pin()?.view(item)?.quantity, quantity);
    }
    let pin = Dispatch::wire_contract()?;
    let contract = Dispatch::router()?;
    let contract = contract.client_contract()?;
    contract.check_pin(&pin)?;
    assert!(pin.contains(r#""output":{"note":"Text?"}"#), "{pin}");
    assert!(contract.check_pin(&pin.replace("Text?", "Text")).is_err());
    let api: Value = serde_json::from_str(&Dispatch::openapi()?)?;
    let output = api.pointer("/paths/~1v1~1items~1{item}~1recount/post/responses/200/content/application~1json/schema/properties/result").ok_or("result")?;
    assert_eq!(
        output.pointer("/properties/note/type"),
        Some(&json!(["string", "null"]))
    );
    assert_eq!(output.get("required"), Some(&json!(["note"])));
    Ok(())
}

fn warehouse() -> Test<(Home<Warehouse>, EntityRef<Item>, worth_query_decl::EntityId)> {
    warehouse_with_count(|_| {})
}

fn warehouse_with_count(
    on_count: impl Fn(u32) + Send + Sync + 'static,
) -> Test<(Home<Warehouse>, EntityRef<Item>, worth_query_decl::EntityId)> {
    let config = HomeConfig::new(
        HomeId::from_bytes([31; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(100))),
        CursorKey::new([3; 32]),
    );
    let (home, _) = HomeBuilder::<Warehouse>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_recipe::<Count>(move |reads, item| {
            let value = reads
                .field(*item, Item::QUANTITY)?
                .present()
                .ok_or_else(|| Error::not_found_entity(item.id()))?;
            on_count(value);
            Ok(value)
        })
        .bind_producer::<Check>(|reads, id| {
            let value = reads.read_field(id, Item::QUANTITY)?;
            if value > 50 {
                return Err(Excess::Capacity.into());
            }
            Ok(value)
        })
        .open()?;
    let author = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let reviewer = home.govern(|tx| tx.set_principal(b"teller", true))?.0;
    for (who, branch, scope, role) in [
        (author, b"enter", b"scope", Ability::Commit),
        (reviewer, b"other", b"staff", Role::Reviewer.ability()),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                grant_named(branch),
                who,
                Rights::of(&[Ability::Enter, Ability::Read, role]),
                GrantTarget::Branch(MAIN),
            ))
        })?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                grant_named(scope),
                who,
                Rights::of(&[Ability::Read, Ability::Write, Ability::Delete]),
                GrantTarget::Scope(ScopeKey::DEFAULT),
            ))
        })?;
    }
    let session = home.session(author)?;
    let item = session.act(Create {})?;
    Ok((home, item, author))
}

#[test]
fn declared_refusal_says_why_and_never_publishes_the_refused_edit() -> Test {
    let (home, item, author) = warehouse()?;
    let path = format!("/v1/items/{}/recount", BASE.encode(item.id().to_le_bytes()));
    let problem = post(&home, &path, "verified", &json!({"quantity":60}), 422)?;
    assert_eq!(problem.get("refusal"), Some(&json!("stock.check")));
    assert_eq!(problem.get("say"), Some(&json!("stock exceeds capacity")));
    let session = home.session(author)?;
    assert_eq!(session.pin()?.view(item)?.quantity, 0);
    session.pin()?.query(Items { version: 3 })?;
    let door = WorthHttpServer::new(home, Dispatch::router()?, Auth, HttpLimits::default())?;
    let mut r = door.reactor()?;
    for (revision, expected) in [(3, true), (4, false)] {
        let id = r.connect(None)?;
        let mut out = Vec::new();
        r.step(
            id,
            &bank::request("GET", &format!("/v1/revisions/{revision}"), "", ""),
            &mut out,
        )?;
        let response = String::from_utf8(out)?;
        assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
        assert_eq!(response.contains(r#""quantity":0"#), expected, "{response}");
    }
    Ok(())
}

#[test]
fn generated_edits_mount_from_entity_membership() -> Test {
    let (home, _, _) = warehouse()?;
    let made = post(
        &home,
        "/v1/new",
        "verified",
        &json!({"revision":7,"quantity":42}),
        200,
    )?;
    let id = made
        .get("result")
        .and_then(|value| value.as_str())
        .ok_or("created entity id")?;
    let page = || exchange(&home, &bank::request("GET", "/v1/revisions/7", "", ""), 200);
    assert!(page()?.contains(id));
    post(
        &home,
        &format!("/v1/update/{id}"),
        "verified",
        &json!({"value_quantity":12}),
        200,
    )?;
    assert!(page()?.contains(r#""quantity":12"#));
    post(
        &home,
        &format!("/v1/remove/{id}"),
        "verified",
        &json!({}),
        200,
    )?;
    assert!(!page()?.contains(id));
    Ok(())
}

#[test]
fn native_read_stream_retries_two_superseded_evaluations_without_revocation() -> Test {
    use std::{sync::mpsc, time::Duration};
    let (request, edits) = mpsc::channel::<(u32, mpsc::Sender<()>)>();
    let (home, item, author) = warehouse_with_count(move |value| {
        if matches!(value, 1 | 2) {
            let (done, committed) = mpsc::channel();
            assert!(request.send((value, done)).is_ok());
            assert!(committed.recv_timeout(Duration::from_secs(10)).is_ok());
        }
    })?;
    let writer = home.session(author)?;
    let server = WorthHttpServer::new(home, Dispatch::router()?, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let connection = reactor.connect(None)?;
    let path = format!(
        "/v1/items/{}/inventory",
        BASE.encode(item.id().to_le_bytes())
    );
    let get = bank::request("GET", &path, "Accept: text/event-stream\r\n", "");
    let mut wire = Vec::new();
    reactor.step(connection, &get, &mut wire)?;
    assert!(std::str::from_utf8(&wire)?.contains(r#""quantity":0"#));
    wire.clear();
    writer.act(Recount { item, quantity: 1 })?;
    assert!(reactor.wait(Some(Duration::ZERO))?);
    std::thread::scope(|scope| -> Test {
        let commits = scope.spawn(move || -> Result<(), &'static str> {
            // Supersede both the first read and its inline retry before handoff.
            for expected in [1, 2] {
                let (seen, done) = edits
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "missing evaluation")?;
                assert_eq!(seen, expected);
                writer
                    .act(Recount {
                        item,
                        quantity: seen + 1,
                    })
                    .map_err(|_| "recount failed")?;
                done.send(()).map_err(|_| "abandoned evaluation")?;
            }
            Ok(())
        });
        let progress = reactor.step(connection, &[], &mut wire)?;
        commits.join().map_err(|_| "writer failed")??;
        assert!(
            !progress.closed && wire.is_empty(),
            "{:?}",
            std::str::from_utf8(&wire)?
        );
        Ok(())
    })?;
    assert!(reactor.wait(Some(Duration::ZERO))? || reactor.next_timeout()? == Some(Duration::ZERO));
    let progress = reactor.step(connection, &[], &mut wire)?;
    let response = std::str::from_utf8(&wire)?;
    assert!(
        !progress.closed && !response.contains("Revoked"),
        "{response}"
    );
    assert!(response.contains(r#""quantity":3"#), "{response}");
    Ok(())
}

#[test]
fn native_review_uses_the_same_disclosed_fields_for_get_and_stream() -> Test {
    let (home, item, _) = warehouse()?;
    let path = format!(
        "/v1/items/{}/revision",
        BASE.encode(item.id().to_le_bytes())
    );
    for headers in ["", "Accept: text/event-stream\r\n"] {
        let response = exchange(&home, &bank::request("GET", &path, headers, ""), 200)?;
        assert!(response.contains(r#""revision":3"#), "{response}");
        assert!(!response.contains("quantity"), "{response}");
        assert_eq!(response.contains("Reset"), !headers.is_empty());
    }
    let door = WorthHttpServer::new(home, Dispatch::router()?, Auth, HttpLimits::default())?;
    let mut reactor = door.reactor()?;
    let connection = reactor.connect(None)?;
    let mut wire = Vec::new();
    reactor.step(connection, &bank::upgrade(), &mut wire)?;
    assert!(wire.starts_with(b"HTTP/1.1 101"));
    wire.clear();
    let subscribe = worth_http::WorthFrame::Subscribe {
        path,
        params: Value::Null,
    };
    reactor.step(connection, &bank::binary(&subscribe)?, &mut wire)?;
    let worth_http::WorthFrame::Reset { page, .. } =
        worth_http::WorthBin::decode(bank::payload(&wire)?)?
    else {
        return Err("expected the initial review".into());
    };
    assert_eq!(page.pointer("/0/fields"), Some(&json!({"revision":3})));
    Ok(())
}

#[test]
fn approval_survives_new_servers_but_never_authorizes_an_altered_payload() -> Test {
    let (home, item, author) = warehouse()?;
    let session = home.session(author)?;
    let base = format!("/v1/items/{}/release", BASE.encode(item.id().to_le_bytes()));
    let plan = post(
        &home,
        &format!("{base}/plan"),
        "verified",
        &json!({"quantity":10}),
        200,
    )?;
    let digest = plan.get("digest").and_then(Value::as_str).ok_or("digest")?;
    assert_eq!(plan.get("review"), Some(&json!({"revision":3})));
    let request = |n| json!({"digest":digest,"payload":{"quantity":n}});
    post(
        &home,
        &format!("{base}/execute"),
        "verified",
        &request(10),
        404,
    )?;
    post(
        &home,
        &format!("{base}/approve"),
        "staff",
        &request(1000),
        412,
    )?;
    post(
        &home,
        &format!("{base}/approve"),
        "staff",
        &request(10),
        200,
    )?;
    post(
        &home,
        &format!("{base}/execute"),
        "verified",
        &request(1000),
        412,
    )?;
    assert_eq!(session.pin()?.view(item)?.quantity, 0);
    let execute = bank::request(
        "POST",
        &format!("{base}/execute"),
        "Content-Type: application/json\r\nIdempotency-Key: release-1\r\n",
        &request(10).to_string(),
    );
    let first = exchange(&home, &execute, 200)?;
    assert_eq!(session.pin()?.view(item)?.revision, 4);
    let retry = exchange(&home, &execute, 200)?;
    assert_eq!(first, retry);
    post(
        &home,
        &format!("{base}/execute"),
        "verified",
        &request(10),
        412,
    )?;
    assert_eq!(session.pin()?.view(item)?.quantity, 10);
    Ok(())
}

#[test]
fn external_supplier_get_post_and_sse_are_byte_identical_across_hidden_inventory() -> Test {
    let left = bank::open()?;
    let right = bank::open()?;
    let other = right.home.session(right.teller)?;
    let hidden = bank::create(&other, bank::HIDDEN, 93451)?;
    assert_eq!(other.pin()?.view(hidden)?.balance, 93451);
    assert!(right
        .home
        .session(right.clerk)?
        .pin()?
        .view(hidden)
        .is_err());
    let server = |w: &bank::World| {
        WorthHttpServer::new(
            w.home.clone(),
            bank::Supplier::router()?,
            Auth,
            HttpLimits::default(),
        )
    };
    let left = server(&left)?;
    let right = server(&right)?;
    let sse = "Accept: text/event-stream\r\n";
    let json = "Content-Type: application/json\r\n";
    let hidden_path = format!(
        "/supply/inventory/{}",
        BASE.encode(hidden.id().to_le_bytes())
    );
    let send = |server: &WorthHttpServer<bank::Bank>, request: &[u8]| -> Test<Vec<u8>> {
        let mut r = server.reactor()?;
        let id = r.connect(None)?;
        bank::step(&mut r, id, request)
    };
    let absent = send(&left, &bank::request("GET", "/absent", "", ""))?;
    for (method, path, headers, input, status) in [
        ("GET", "/supply/inventory", "", "", 200),
        ("GET", "/supply/inventory", sse, "", 200),
        ("POST", "/supply/receive", json, r#"{"amount":1}"#, 200),
        ("GET", "/supply/audit", "", "", 404),
        ("GET", "/supply/audit", sse, "", 404),
        ("POST", hidden_path.as_str(), json, r#"{"balance":1}"#, 404),
    ] {
        let request = bank::request(method, path, headers, input);
        let bytes = send(&left, &request)?;
        assert_eq!(bytes, send(&right, &request)?, "{method} {path}");
        let response = std::str::from_utf8(&bytes)?;
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        if status == 404 {
            assert!(response.contains("NOT_AVAILABLE"));
            assert_eq!(bytes, absent);
        } else if headers == sse {
            assert!(response.contains("Reset"), "{response}");
        } else if method == "GET" {
            assert!(response.contains("ETag:"));
        } else {
            assert!(response.contains("Executed"));
        }
    }
    Ok(())
}

#[test]
fn generated_clients_follow_published_paths_and_require_nullable_results() -> Test {
    let api: Value = serde_json::from_str(&Dispatch::openapi()?)?;
    assert_eq!(api.pointer("/openapi"), Some(&json!("3.1.0")));
    for verb in ["plan", "approve", "execute"] {
        let path = format!("/paths/~1v1~1items~1{{item}}~1release~1{verb}/post");
        let operation = api.pointer(&path).ok_or(path)?;
        assert_eq!(
            operation.pointer("/parameters/0/name"),
            Some(&json!("item"))
        );
        assert!(operation
            .pointer("/requestBody/content/application~1json/schema/properties/item")
            .is_none());
    }
    let mut routes = Dispatch::router()?;
    routes.action::<NarrowWire>("/small/{d}")?;
    routes.query::<Lots>("/body")?;
    routes.query::<Lots>("/path/{code}")?;
    let bundle = routes
        .client_contract()?
        .plan(worth_http::ClientTarget::TypeScript)?;
    let route = bundle
        .files()
        .get("routes/post_v1_items_item_release.ts")
        .ok_or("release module")?;
    for verb in ["plan", "approve", "execute"] {
        assert!(route.contains(&format!("post_v1_items_item_release_{verb}(")));
    }
    let root = std::env::temp_dir()
        .canonicalize()?
        .join(format!("dispatch-client-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    bundle.sync_dir(&root)?;
    std::fs::write(
        root.join("count.ts"),
        r#"
import {post_v1_items_item_release_plan as plan, post_v1_items_item_recount as recount, type post_v1_items_item_recount_output as Receipt} from './index';

import {post_small_d as narrow, type get_body_params, type get_path_code_params} from './index';

async function count() {
  const body: get_body_params = {code: null};
  if (false) {
    // @ts-expect-error a nullable query parameter still has to be supplied
    const absent: get_body_params = {};
    // @ts-expect-error path segments cannot be null
    const path: get_path_code_params = body;
    // @ts-expect-error optional action fields become required in paths
    await narrow(async () => { throw Error(); }, {a: 0, b: 0, c: 0});
    void [absent, path];
  }
  const exact = {a: -128, b: -32768, c: 255, d: 65535};
  for (const bad of [{a: -129}, {b: 32768}, {c: -1}, {d: 65536}]) {
    const reply = await narrow(async () => { throw Error('sent out-of-range input'); }, {...exact, ...bad});
    if (reply.ok || reply.error !== 'decode') throw Error('failed to reject out-of-range input');
  }
  const review = (value: unknown) => plan(async () => ({
    status: 200, body: JSON.stringify({digest: 'abc', review: value})
  }), {item: 'x', quantity: 1});
  const planned = await review({revision: 3});
  if (!planned.ok || planned.review.revision !== 3) throw Error('missing disclosed review');
  if ((await review({quantity: 1})).ok) throw Error('accepted action arguments as review');
  if ((await review({revision: "3"})).ok) throw Error('accepted an ill-typed revision');
  const receipts: Receipt[] = [{note: 'counted'}, {note: null}];
  if (false) {
    // @ts-expect-error null is explicit, the member cannot be omitted
    receipts.push({});
    // @ts-expect-error the only non-null value is text
    receipts.push({note: 1});
  }
  const send = (result: unknown) => recount(async () => ({
    status: 200, body: JSON.stringify({outcome: 'Executed', result})
  }), {item: 'x', quantity: 1});
  for (const receipt of receipts) {
    const reply = await send(receipt);
    if (!reply.ok || reply.outcome !== 'Executed') throw Error('missing receipt');
    const note: string | null = reply.value.note;
    if (note !== receipt.note) throw Error('wrong note');
  }
  for (const invalid of [{}, {note: 1}, {note: null, extra: 1}]) {
    if ((await send(invalid)).ok) throw Error('accepted malformed receipt');
  }
}
void count();
"#,
    )?;
    let status = std::process::Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
        .current_dir(&root)
        .args([
            "--strict",
            "--noUnusedLocals",
            "--target",
            "ES2022",
            "--module",
            "Node16",
            "count.ts",
        ])
        .status()?;
    assert!(status.success());
    let node = std::process::Command::new("node")
        .current_dir(&root)
        .arg("count.js")
        .status()?;
    std::fs::remove_dir_all(root)?;
    assert!(node.success());
    Ok(())
}

#[test]
fn quorum_subroutes_cannot_be_shadowed() -> Test {
    for path in [
        "/v1/items/{item}/release/plan",
        "/v1/items/{item}/release/approve",
        "/v1/items/{item}/release/execute",
        "/v1/items/fixed/release/execute",
    ] {
        let mut routes = Dispatch::router()?;
        assert!(routes.action::<Recount>(path).is_err(), "{path}");
    }
    Ok(())
}

#[worth_query_host::action(name = "stock.narrow", writes(Item))]
pub fn narrow_wire(
    _: &mut Draft<'_, Warehouse, NarrowWire>,
    a: i8,
    b: i16,
    c: u8,
    d: Option<u16>,
) -> Result<(), Error> {
    let _ = (a, b, c, d);
    Ok(())
}

#[test]
fn narrow_wire_fields_keep_signedness_and_width() -> Test {
    let mut routes = Dispatch::router()?;
    routes.action::<NarrowWire>("/small/{d}")?;
    let contract = routes.client_contract()?;
    let pin: Value = serde_json::from_str(&contract.wire_contract())?;
    assert_eq!(
        pin.pointer("/POST ~1small~1{d}/input")
            .ok_or("action inputs")?,
        &json!({"a":"I8","b":"I16","c":"U8","d":"U16"})
    );
    Ok(())
}
#[test]
fn added_response_fields_break_an_exact_old_client() -> Test {
    let routes = Dispatch::router()?;
    let contract = routes.client_contract()?;
    let mut prior = worth_http::WorthHttpRouter::<Warehouse>::new();
    prior.query::<OldItems>("/v1/revisions/{revision}")?;
    let old = prior.client_contract()?.wire_contract();
    prior.client_contract()?.check_pin(&old)?;
    let Err(worth_http::Error::Contract(message)) = contract.check_pin(&old) else {
        return Err("old exact decoder cannot accept added fields".into());
    };
    assert!(message.contains("quantity"), "{message}");
    Ok(())
}

#[derive(WorthEntity)]
#[worth(name = "stock.lot")]
pub struct Lot {
    pub code: Option<i16>,
    pub count: u8,
}

#[worth_query_decl::listing(name="stock.lots",from=Lot,public,order_by(count))]
pub struct Lots {
    #[worth(on=code)]
    pub code: Option<i16>,
}

#[test]
fn nullable_query_values_are_required_and_path_parameters_cannot_be_null() -> Test {
    let mut routes = worth_http::WorthHttpRouter::<Warehouse>::new();
    routes.query::<Lots>("/body")?;
    routes.query::<Lots>("/path/{code}")?;
    let contract = routes.client_contract()?;
    let pin: Value = serde_json::from_str(&contract.wire_contract())?;
    assert_eq!(
        pin.pointer("/GET ~1body/params/code").ok_or("body code")?,
        "I16?"
    );
    assert_eq!(
        pin.pointer("/GET ~1path~1{code}/params/code")
            .ok_or("path code")?,
        "I16"
    );
    let bundle = contract.plan(worth_http::ClientTarget::TypeScript)?;
    let module = |route: &str| bundle.files().get(route).ok_or("missing module");
    assert!(module("routes/get_body.ts")?.contains("\"code\": number | null;"));
    assert!(module("routes/get_path_code.ts")?.contains("\"code\": number;"));
    Ok(())
}
