use super::*;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Flag {
    enabled: bool,
    revision: u32,
}

#[derive(Serialize)]
struct Receipt {
    applied: bool,
    revision: u32,
}

struct SetFlag;
impl ActionCodec<Update> for SetFlag {
    type Input = Flag;
    type Output = Receipt;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}
impl DescribableActionCodec<Update> for SetFlag {
    fn input() -> JsonRecord<Flag> {
        JsonRecord::<Flag>::default()
            .boolean("enabled", |flag| &flag.enabled)
            .u32("revision", |flag| &flag.revision)
    }
    fn output() -> JsonRecord<Receipt> {
        JsonRecord::<Receipt>::default()
            .boolean("applied", |receipt| &receipt.applied)
            .u32("revision", |receipt| &receipt.revision)
    }
}

fn flags(routes: &mut WorthHttpRouter<Bank>, world: &World) -> Test {
    let account = world.account;
    routes.conditional_action::<Update, SetFlag, Flags, Page>(
        "/flags",
        |_| Flags,
        move |draft, flag| {
            draft.set(account, Account::CLASS, Some(flag.enabled))?;
            Ok(Receipt {
                applied: flag.enabled,
                revision: flag.revision,
            })
        },
    )?;
    Ok(())
}

pub(super) fn bank(world: &World) -> Test<WorthHttpRouter<Bank>> {
    let mut routes = router("/flags")?;
    flags(&mut routes, world)?;
    Ok(routes)
}

#[derive(Deserialize, Serialize)]
struct Wide {
    signed: i64,
    unsigned: u64,
}
impl ActionCodec<Update> for Wide {
    type Input = Self;
    type Output = Self;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}
impl DescribableActionCodec<Update> for Wide {
    fn input() -> JsonRecord<Self> {
        JsonRecord::<Self>::default()
            .i64("signed", |value| &value.signed)
            .u64("unsigned", |value| &value.unsigned)
    }
    fn output() -> JsonRecord<Self> {
        Self::input()
    }
}

pub(super) fn wide(routes: &mut WorthHttpRouter<Bank>, world: &World) -> Test {
    let account = world.account;
    routes.action::<Update, Wide>("/wide", move |draft, value| {
        draft.set(account, Account::NOTE, value.signed)?;
        Ok(Wide {
            signed: value.signed,
            unsigned: value.unsigned,
        })
    })?;
    Ok(())
}

#[test]
fn post_and_get_share_a_path_without_order_or_failed_mount_drift() -> Test {
    let world = open()?;
    let original = bank(&world)?;
    let mut reversed = WorthHttpRouter::new();
    flags(&mut reversed, &world)?;
    reversed.query::<Flags, Page>("/flags")?;
    reversed.query::<Owners, Page>("/owners")?;
    assert!(reversed
        .action::<Update, Json>("/flags", |_, value| Ok(*value))
        .is_err());
    assert!(reversed
        .action::<Update, SetFlag>("bad", |_, _| Err(Error::Invalid))
        .is_err());
    let original = original.client_contract()?;
    let reversed = reversed.client_contract()?;
    assert_eq!(original.contract_digest(), reversed.contract_digest());
    for target in [
        ClientTarget::Python,
        ClientTarget::TypeScript,
        ClientTarget::OpenApi,
    ] {
        assert_eq!(original.plan(target)?, reversed.plan(target)?);
    }
    let api = original.plan(ClientTarget::OpenApi)?;
    let spec: Value = serde_json::from_str(api.files().get("openapi.json").ok_or("spec")?)?;
    assert!(spec.pointer("/paths/~1flags/get").is_some());
    let post = spec.pointer("/paths/~1flags/post").ok_or("POST")?;
    assert_eq!(post.pointer("/operationId"), Some(&json!("post_flags")));
    assert_eq!(
        post.pointer("/parameters/0/name"),
        Some(&json!("Idempotency-Key"))
    );
    assert_eq!(post.pointer("/parameters/1/name"), Some(&json!("If-Match")));
    assert_eq!(
        post.pointer("/requestBody/content/application~1json/schema/properties/revision/maximum"),
        Some(&json!(u32::MAX))
    );
    let outcomes = post
        .pointer("/responses/200/content/application~1json/schema/oneOf")
        .ok_or("outcomes")?;
    assert_eq!(
        outcomes.pointer("/0/properties/result/properties/applied/type"),
        Some(&json!("boolean"))
    );
    assert_eq!(
        outcomes.pointer("/1/properties/route/const"),
        Some(&json!("/flags"))
    );
    assert!(post
        .pointer("/responses/412/content/application~1problem+json/schema")
        .is_some());
    Ok(())
}

#[test]
fn undeclared_input_and_mismatched_output_cannot_commit() -> Test {
    struct WrongKey;
    impl ActionCodec<Update> for WrongKey {
        type Input = Flag;
        type Output = Receipt;
        const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
    }
    impl DescribableActionCodec<Update> for WrongKey {
        fn input() -> JsonRecord<Flag> {
            SetFlag::input()
        }
        fn output() -> JsonRecord<Receipt> {
            JsonRecord::<Receipt>::default()
                .boolean("wrong", |receipt| &receipt.applied)
                .u32("revision", |receipt| &receipt.revision)
        }
    }
    let world = open()?;
    let account = world.account;
    let mut routes = bank(&world)?;
    routes.action::<Update, WrongKey>("/wrong-key", move |draft, flag| {
        draft.set(account, Account::CLASS, Some(flag.enabled))?;
        Ok(Receipt {
            applied: flag.enabled,
            revision: flag.revision,
        })
    })?;
    let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let id = reactor.connect(None)?;
    let read = request("GET", "/flags", "", "");
    let before = step(&mut reactor, id, &read)?;
    assert!(before.starts_with(b"HTTP/1.1 200 "));
    for (path, input, expected) in [
        (
            "/flags",
            r#"{"enabled":true,"revision":1,"extra":0}"#,
            "400",
        ),
        ("/wrong-key", r#"{"enabled":true,"revision":1}"#, "500"),
    ] {
        let writer = reactor.connect(None)?;
        let reply = step(&mut reactor, writer, &request("POST", path, "", input))?;
        assert!(reply.starts_with(format!("HTTP/1.1 {expected} ").as_bytes()));
        assert_eq!(step(&mut reactor, id, &read)?, before);
    }
    Ok(())
}

#[test]
fn unsigned_output_alone_blocks_typescript_but_not_python() -> Test {
    #[derive(Serialize)]
    struct Sequence {
        next: u64,
    }
    impl ActionCodec<Update> for Sequence {
        type Input = Flag;
        type Output = Self;
        const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
    }
    impl DescribableActionCodec<Update> for Sequence {
        fn input() -> JsonRecord<Flag> {
            SetFlag::input()
        }
        fn output() -> JsonRecord<Self> {
            JsonRecord::<Self>::default().u64("next", |value| &value.next)
        }
    }
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.action::<Update, Sequence>("/advance", |_, _| Ok(Sequence { next: u64::MAX }))?;
    let dir = Output::new("unsigned-output")?;
    let contract = routes.client_contract()?;
    assert!(matches!(
        contract
            .plan(ClientTarget::TypeScript)
            .map(|bundle| bundle.sync_dir(&dir.0)),
        Err(ClientContractError::LossyNumber {
            method: "POST",
            path: "/advance",
            reason: "next"
        })
    ));
    assert_eq!(fs::read_dir(&dir.0)?.count(), 0);
    contract.plan(ClientTarget::Python)?;
    assert!(routes
        .mount_dev_client_feed(ClientTarget::TypeScript)
        .is_err());
    routes.query::<Owners, Page>("/after-refusal")?;
    Ok(())
}

#[test]
fn wide_action_refuses_lossy_plans_before_sync() -> Test {
    let world = open()?;
    let mut routes = bank(&world)?;
    wide(&mut routes, &world)?;
    let dir = Output::new("wide")?;
    let contract = routes.client_contract()?;
    let plan = contract
        .plan(ClientTarget::TypeScript)
        .map(|bundle| bundle.sync_dir(&dir.0));
    assert!(matches!(
        plan,
        Err(ClientContractError::LossyNumber {
            method: "POST",
            path: "/wide",
            reason: "signed"
        })
    ));
    assert_eq!(fs::read_dir(&dir.0)?.count(), 0);
    contract.plan(ClientTarget::Python)?;
    contract.plan(ClientTarget::OpenApi)?;
    Ok(())
}

pub(super) fn extra(routes: &mut WorthHttpRouter<Bank>, path: &'static str) -> Test {
    routes.action::<Update, SetFlag>(path, |_, flag| {
        Ok(Receipt {
            applied: flag.enabled,
            revision: flag.revision,
        })
    })?;
    Ok(())
}

#[test]
fn changing_one_action_preserves_all_other_module_mtimes() -> Test {
    let world = open()?;
    let mut first = bank(&world)?;
    extra(&mut first, "/other-flag")?;
    let mut next = bank(&world)?;
    extra(&mut next, "/other_flag")?;
    for (target, ext) in [
        (ClientTarget::TypeScript, "ts"),
        (ClientTarget::Python, "py"),
    ] {
        let dir = Output::new(ext)?;
        let bundle = first.client_contract()?.plan(target)?;
        let initial = bundle.sync_dir(&dir.0)?;
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        for path in bundle.files().keys() {
            fs::File::options()
                .write(true)
                .open(dir.0.join(path))?
                .set_modified(old)?;
        }
        let edited = next.client_contract()?.plan(target)?;
        assert!(edited.verify_dir(&dir.0).is_err());
        let report = edited.sync_dir(&dir.0)?;
        assert_ne!(report.contract_digest, initial.contract_digest);
        assert_eq!(report.written, [format!("routes/post_other_flag.{ext}")]);
        assert_eq!(report.unchanged.len() + 1, initial.written.len());
        for path in report.unchanged {
            assert_eq!(dir.0.join(path).metadata()?.modified()?, old);
        }
        edited.verify_dir(&dir.0)?;
    }
    Ok(())
}
