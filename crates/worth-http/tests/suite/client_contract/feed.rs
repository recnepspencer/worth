use super::*;

#[test]
fn feed_is_absent_by_default_and_never_serves_unlisted_paths() -> Test {
    for enabled in [false, true] {
        let world = open()?;
        let mut routes = subscriptions::bank(&world, "/by-owner", "/file")?;
        if enabled {
            routes.mount_dev_client_feed(ClientTarget::TypeScript)?;
            routes.mount_dev_client_feed(ClientTarget::OpenApi)?;
            assert!(routes.query::<Owners>("/late").is_err());
            assert!(routes
                .mount_dev_client_feed(ClientTarget::TypeScript)
                .is_err());
        }
        let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
        let mut reactor = server.reactor()?;
        let anonymous = reactor.connect(None)?;
        let reply = step(
            &mut reactor,
            anonymous,
            b"GET /_devtools/client-contract/typescript/manifest HTTP/1.1\r\nHost: bank\r\n\r\n",
        )?;
        assert!(reply.starts_with(b"HTTP/1.1 401 "));
        reactor.disconnect(anonymous);
        for (suffix, status) in [
            ("typescript/manifest", 200),
            ("openapi/file?path=openapi.json", 200),
            ("typescript/file?path=routes%2Fpost_flags.ts", 200),
            ("typescript/file?path=routes%2Flive_by_owner.ts", 200),
            ("typescript/file?path=routes%2Fmedia_file.ts", 200),
            ("unknown/manifest", 404),
            ("typescript/file?path=missing.ts", 404),
            ("typescript/file?path=../runtime.ts", 400),
            ("typescript/file?path=/runtime.ts", 400),
            ("typescript/file?path=%2Fruntime.ts", 400),
            ("typescript/file?path=routes\\post_flags.ts", 400),
            ("typescript/file?path=%2e%2e%2fruntime.ts", 400),
            ("typescript/file?path=.worth-client-manifest.json", 404),
            ("typescript/file?path=missing.py&path=runtime.ts", 400),
            ("typescript/file?name=runtime.ts", 400),
            ("typescript/file?path=%zz", 400),
        ] {
            let id = reactor.connect(None)?;
            let path = format!("/_devtools/client-contract/{suffix}");
            let reply = step(&mut reactor, id, &request("GET", &path, "", ""))?;
            let expected = if enabled { status } else { 404 };
            assert!(
                reply.starts_with(format!("HTTP/1.1 {expected} ").as_bytes()),
                "{path}: {}",
                String::from_utf8_lossy(&reply)
            );
            reactor.disconnect(id);
        }
        // A client builds the file target with the same encoder.
        let file = "/_devtools/client-contract/typescript/file";
        let path = append_query_param(file, "path", "routes/post_flags.ts");
        let id = reactor.connect(None)?;
        let reply = step(&mut reactor, id, &request("GET", &path, "", ""))?;
        let expected = if enabled { 200 } else { 404 };
        assert!(reply.starts_with(format!("HTTP/1.1 {expected} ").as_bytes()));
        reactor.disconnect(id);
        let id = reactor.connect(None)?;
        let reply = step(
            &mut reactor,
            id,
            &request(
                "POST",
                "/_devtools/client-contract/typescript/manifest",
                "",
                "{}",
            ),
        )?;
        assert!(reply.starts_with(b"HTTP/1.1 404 "));
    }
    Ok(())
}

#[test]
fn typescript_feed_syncs_only_changed_feed_bytes_and_prunes_retired_routes() -> Test {
    let dir = Output::new("feed")?;
    for revision in ["first", "edited"] {
        let world = open()?;
        let mut routes = subscriptions::bank(&world, "/by-owner", "/file")?;
        if revision == "first" {
            actions::extra(&mut routes, "/set-flag")?;
            actions::extra(&mut routes, "/retired")?;
        } else {
            actions::extra(&mut routes, "/set_flag")?;
        }
        let contract = routes.client_contract()?;
        let expected = contract.plan(ClientTarget::TypeScript)?;
        let digest = contract
            .contract_digest()
            .map(|byte| format!("{byte:02x}"))
            .concat();
        routes.mount_dev_client_feed(ClientTarget::TypeScript)?;
        let mut python = consumers::python();
        python
            .current_dir(&dir.0)
            .env("REVISION", revision)
            .env("DIGEST", digest)
            .args(["-B", "-c", include_str!("feed.py")]);
        consumers::exercise(python, routes, world)?;
        for (path, body) in expected.files() {
            assert_eq!(fs::read(dir.0.join(path))?, body.as_bytes(), "{path}");
        }
    }
    Ok(())
}
