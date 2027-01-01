//! A distinct reviewer approves the exact quantity on the current revision.
//! Each request constructs its own server, sharing only the durable home.
use super::bank::{self, Auth, Test};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use serde_json::{json, Value};
use std::{num::NonZeroU8, sync::Arc};
use worth_http::{HttpLimits, WorthHttpServer};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthAbilities, WorthAction, WorthApprovalCase, WorthEntity, WorthQuery,
};
use worth_query_host::{
    grant_named, Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, Run,
    SnapshotRead, MAIN,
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
#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item {
    revision: u32,
    quantity: u32,
}
#[derive(WorthEntity)]
#[worth(name = "stock.basis")]
pub struct Basis {
    revision: u32,
}
#[derive(WorthApprovalCase)]
#[worth(name="stock.revision",subject=Item,output=Basis,reads(Item::REVISION))]
pub struct Revision;
#[derive(WorthAction)]
#[worth(name="stock.release",subject=item,writes(Item::QUANTITY),quorum=RULE,approves=Revision)]
pub struct Release {
    item: EntityRef<Item>,
    quantity: u32,
}
impl InstalledAction<Warehouse> for Release {
    type Output = ();
    type Refusal = Error;
    fn apply(d: &mut Draft<'_, Warehouse, Self>, input: Self, _: &()) -> Result<(), Error> {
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
#[derive(WorthQuery)]
#[worth(name="stock.items",from=Item,ability=Read,order_by(revision))]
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
#[worth_query_host::action(name="stock.recount",subject=item,writes(Item::QUANTITY))]
pub fn recount(
    d: &mut Draft<'_, Warehouse, Recount>,
    item: EntityRef<Item>,
    quantity: u32,
) -> Result<(), Error> {
    d.set(item, Item::QUANTITY, quantity)
}

worth_program! {
    pub struct Warehouse;
    name:"warehouse",
    declare:[Item,Role,Create,Release,Items,Recount,Check],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    expose Dispatch at "/v1" {
        read Items => "revisions/{revision}",
        act Recount => "items/{item}/recount",
        act Release => "items/{item}/release",
    }
}

fn post(home: &Home<Warehouse>, path: &str, who: &str, body: &Value, status: u16) -> Test<Value> {
    let door = WorthHttpServer::new(
        home.clone(),
        Dispatch::router()?,
        Auth,
        HttpLimits::default(),
    )?;
    let mut r = door.reactor()?;
    let id = r.connect(None)?;
    let request = String::from_utf8(bank::request(
        "POST",
        path,
        "Content-Type: application/json\r\n",
        &body.to_string(),
    ))?
    .replace("Bearer verified", &format!("Bearer {who}"));
    let mut out = Vec::new();
    r.step(id, request.as_bytes(), &mut out)?;
    let text = String::from_utf8(out)?;
    assert!(text.starts_with(&format!("HTTP/1.1 {status} ")), "{text}");
    Ok(serde_json::from_str(
        text.split_once("\r\n\r\n").ok_or("body")?.1,
    )?)
}

fn warehouse() -> Test<(Home<Warehouse>, EntityRef<Item>, worth_query_decl::EntityId)> {
    let config = HomeConfig::new(
        HomeId::from_bytes([31; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(100))),
        CursorKey::new([3; 32]),
    );
    let (home, _) = HomeBuilder::<Warehouse>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_producer::<Check>(|reads, id| {
            let value = reads.read_field(id, Item::QUANTITY)?;
            if value > 50 {
                return Err(Excess::Capacity.into());
            }
            Ok(value)
        })
        .bind_case::<Release>(|reads, id, _| {
            let revision = reads
                .field(id, Item::REVISION)?
                .present()
                .ok_or_else(|| Error::not_found_entity(id.id()))?;
            Ok(reads.case(Basis { revision }))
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
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(ScopeKey::DEFAULT),
            ))
        })?;
    }
    let session = home.session(author)?;
    let item = session.act(Run::fresh(Create {}))?.executed()?.0;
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
    assert_eq!(plan.pointer("/review/quantity"), Some(&json!(10)));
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
    post(
        &home,
        &format!("{base}/execute"),
        "verified",
        &request(10),
        200,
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
fn generated_plan_and_vote_clients_follow_the_published_paths() -> Test {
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
    let bundle = Dispatch::typescript()?;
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
    let status = std::process::Command::new("tsc")
        .current_dir(&root)
        .args([
            "--strict",
            "--noUnusedLocals",
            "--noEmit",
            "--target",
            "ES2022",
            "--module",
            "Node16",
            "index.ts",
        ])
        .status()?;
    std::fs::remove_dir_all(root)?;
    assert!(status.success());
    Ok(())
}
