use super::*;
json_record! { struct Flag { enabled: bool, revision: u32 } }
json_record! { struct Receipt { applied: bool, revision: u32 } }

struct SetFlag;
impl ActionCodec<Update> for SetFlag {
    type Input = Flag;
    type Output = Receipt;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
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

json_record! { struct Wide { signed: i64, unsigned: u64 } }
impl ActionCodec<Update> for Wide {
    type Input = Self;
    type Output = Self;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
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
fn undeclared_input_cannot_commit() -> Test {
    let world = open()?;
    let routes = bank(&world)?;
    let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let id = reactor.connect(None)?;
    let read = request("GET", "/flags", "", "");
    let before = step(&mut reactor, id, &read)?;
    assert!(before.starts_with(b"HTTP/1.1 200 "));
    for input in [
        r#"{"enabled":true,"revision":1,"extra":0}"#,
        r#"{"enabled":true}"#,
    ] {
        let writer = reactor.connect(None)?;
        let reply = step(&mut reactor, writer, &request("POST", "/flags", "", input))?;
        assert!(reply.starts_with(b"HTTP/1.1 400 "));
        assert_eq!(step(&mut reactor, id, &read)?, before);
    }
    Ok(())
}

#[test]
fn unsigned_output_alone_blocks_typescript_but_not_python() -> Test {
    json_record! { struct Sequence { next: u64 } }
    impl ActionCodec<Update> for Sequence {
        type Input = Flag;
        type Output = Self;
        const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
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

json_record! {
    /// Details for the edit.
    #[derive(Debug, Clone)]
    struct Detail {
    #[serde(rename = "mro")] title: String,
    /// Defaults to zero.
    #[serde(rename = "count", default)] total: u32,
    note: Option<String>,
} }
json_record! { struct Edit { enabled: bool, revision: u32, detail: Detail } }
impl ActionCodec<Update> for Edit {
    type Input = Self;
    type Output = Self;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}

pub(super) fn edit(routes: &mut WorthHttpRouter<Bank>) -> Test {
    routes.action::<Update, Edit>("/edit", |_, v| {
        Ok(Edit {
            enabled: v.enabled,
            revision: v.revision,
            detail: Detail {
                title: v.detail.title.clone(),
                total: v.detail.total,
                note: v.detail.note.clone(),
            },
        })
    })?;
    Ok(())
}

#[test]
fn changed_rust_record_and_mount_capability_reach_every_target() -> Test {
    let world = open()?;
    let mut original = WorthHttpRouter::<Bank>::new();
    extra(&mut original, "/flags")?;
    let mut conditional = WorthHttpRouter::new();
    flags(&mut conditional, &world)?;
    let mut before = WorthHttpRouter::<Bank>::new();
    extra(&mut before, "/edit")?;
    let mut after = WorthHttpRouter::<Bank>::new();
    edit(&mut after)?;
    for (a, b, slug) in [
        (&original, &conditional, "flags"),
        (&before, &after, "edit"),
    ] {
        let a = a.client_contract()?;
        let b = b.client_contract()?;
        assert_ne!(a.contract_digest(), b.contract_digest());
        for (target, ext) in [
            (ClientTarget::Python, "py"),
            (ClientTarget::TypeScript, "ts"),
        ] {
            let name = format!("routes/post_{slug}.{ext}");
            assert_ne!(
                a.plan(target)?.files().get(&name),
                b.plan(target)?.files().get(&name)
            );
        }
    }
    let api = after.client_contract()?.plan(ClientTarget::OpenApi)?;
    let doc: Value = serde_json::from_str(api.files().get("openapi.json").ok_or("spec")?)?;
    let post = doc.pointer("/paths/~1edit/post").ok_or("edit")?;
    assert_eq!(post.pointer("/parameters/1"), None);
    let input = post
        .pointer("/requestBody/content/application~1json/schema")
        .ok_or("input")?;
    assert_eq!(
        input.pointer("/required"),
        Some(&json!(["enabled", "revision", "detail"]))
    );
    assert_eq!(
        input.pointer("/properties/detail/required"),
        Some(&json!(["mro"]))
    );
    assert_eq!(post.pointer("/responses/200/content/application~1json/schema/oneOf/0/properties/result/properties/detail/required"),Some(&json!(["mro","count","note"])));
    let server = WorthHttpServer::new(world.home, after, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let body = r#"{"enabled":true,"revision":1,"detail":{"mro":"a"}}"#;
    for (headers, data, expected) in [
        ("", body, 200),
        ("If-Match: \"x\"\r\n", body, 412),
        ("", r#"{"enabled":true,"revision":1}"#, 400),
    ] {
        let id = reactor.connect(None)?;
        let reply = step(&mut reactor, id, &request("POST", "/edit", headers, data))?;
        assert!(
            reply.starts_with(format!("HTTP/1.1 {expected} ").as_bytes()),
            "{}",
            String::from_utf8_lossy(&reply)
        );
    }
    Ok(())
}

#[test]
fn mounted_record_supplies_both_wire_directions_even_with_different_serde_names() -> Test {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Local {
        local_name: bool,
        revision: u32,
    }
    impl JsonRecord for Local {
        fn record() -> JsonObject<Self> {
            Flag::record().map(
                |flag| Self {
                    local_name: flag.enabled,
                    revision: flag.revision,
                },
                |local| Flag {
                    enabled: local.local_name,
                    revision: local.revision,
                },
            )
        }
    }
    impl ActionCodec<Update> for Local {
        type Input = Self;
        type Output = Self;
        const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
    }
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.action::<Update, Local>("/local", |_, value| {
        Ok(Local {
            local_name: !value.local_name,
            revision: value.revision,
        })
    })?;
    let spec = routes.client_contract()?.plan(ClientTarget::OpenApi)?;
    let doc: Value = serde_json::from_str(spec.files().get("openapi.json").ok_or("spec")?)?;
    let post = doc.pointer("/paths/~1local/post").ok_or("action")?;
    assert_eq!(
        post.pointer("/requestBody/content/application~1json/schema/required"),
        Some(&json!(["enabled", "revision"]))
    );
    let server = WorthHttpServer::new(open()?.home, routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let id = reactor.connect(None)?;
    let body = r#"{"enabled":true,"revision":1}"#;
    let reply = step(&mut reactor, id, &request("POST", "/local", "", body))?;
    let (_, text) = std::str::from_utf8(&reply)?
        .split_once("\r\n\r\n")
        .ok_or("response")?;
    let result: Value = serde_json::from_str(text)?;
    assert_eq!(
        result.get("result"),
        Some(&json!({"enabled":false, "revision":1}))
    );
    Ok(())
}
