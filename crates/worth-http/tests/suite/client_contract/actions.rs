use super::*;

fn flags(routes: &mut WorthHttpRouter<Bank>, _world: &World) -> Test {
    routes.action::<SetFlagAction>("/flags")?;
    Ok(())
}

pub(super) fn bank(world: &World) -> Test<WorthHttpRouter<Bank>> {
    let mut routes = router("/flags")?;
    flags(&mut routes, world)?;
    Ok(routes)
}

pub(super) fn wide(routes: &mut WorthHttpRouter<Bank>, _world: &World) -> Test {
    routes.action::<WideAction>("/wide")?;
    Ok(())
}

#[test]
fn post_and_get_share_a_path_without_order_or_failed_mount_drift() -> Test {
    let world = open()?;
    let original = bank(&world)?;
    let mut reversed = WorthHttpRouter::new();
    flags(&mut reversed, &world)?;
    reversed.query::<Flags>("/flags")?;
    reversed.query::<Owners>("/owners")?;
    assert!(reversed.action::<Deposit>("/flags").is_err());
    assert!(reversed.action::<SetFlagAction>("bad").is_err());
    let original = original.client_contract()?;
    let reversed = reversed.client_contract()?;
    assert_eq!(original.contract_digest(), reversed.contract_digest());
    for target in [ClientTarget::TypeScript, ClientTarget::OpenApi] {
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
fn undeclared_input_and_out_of_range_numbers_cannot_commit() -> Test {
    let world = open()?;
    let routes = bank(&world)?;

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
        ("/flags", r#"{"enabled":true,"revision":-1}"#, "400"),
    ] {
        let writer = reactor.connect(None)?;
        let reply = step(&mut reactor, writer, &request("POST", path, "", input))?;
        assert!(reply.starts_with(format!("HTTP/1.1 {expected} ").as_bytes()));
        assert_eq!(step(&mut reactor, id, &read)?, before);
    }
    Ok(())
}

#[test]
fn wide_action_inputs_and_receipts_are_bigints() -> Test {
    let world = open()?;
    let mut routes = bank(&world)?;
    wide(&mut routes, &world)?;
    routes.action::<AdvanceSequence>("/advance")?;
    let contract = routes.client_contract()?;
    let bundle = contract.plan(ClientTarget::TypeScript)?;
    let files = bundle.files();
    assert!(files
        .get("routes/post_advance.ts")
        .ok_or("sequence")?
        .contains(r#""next": bigint"#));
    assert!(files
        .get("routes/post_wide.ts")
        .ok_or("wide")?
        .contains(r#""signed": bigint"#));
    contract.plan(ClientTarget::OpenApi)?;
    Ok(())
}

pub(super) fn extra(routes: &mut WorthHttpRouter<Bank>, path: &'static str) -> Test {
    routes.action::<SetFlagAction>(path)?;
    Ok(())
}

#[test]
fn changing_one_action_preserves_all_other_module_mtimes() -> Test {
    let world = open()?;
    let mut first = bank(&world)?;
    extra(&mut first, "/other-flag")?;
    let mut next = bank(&world)?;
    extra(&mut next, "/other_flag")?;
    {
        let (target, ext) = (ClientTarget::TypeScript, "ts");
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
