use super::*;

#[test]
fn production_router_has_no_contract_feed() -> Test {
    let world = open()?;
    let routes = subscriptions::bank(&world, "/by-owner", "/file")?;
    let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    for method in ["GET", "POST"] {
        let id = reactor.connect(None)?;
        let reply = step(
            &mut reactor,
            id,
            &request(
                method,
                "/_devtools/client-contract/python/manifest",
                "",
                if method == "GET" { "" } else { "{}" },
            ),
        )?;
        assert!(reply.starts_with(b"HTTP/1.1 404 "));
    }
    Ok(())
}

#[test]
fn watcher_follows_real_manifests_and_downloads_only_edited_modules() -> Test {
    let dir = Output::new("feed")?;
    let world = open()?;
    for revision in ["first", "edited"] {
        let mut routes = subscriptions::bank(&world, "/by-owner", "/file")?;
        if revision == "first" {
            actions::extra(&mut routes, "/set-flag")?;
            actions::extra(&mut routes, "/retired")?;
        } else {
            actions::extra(&mut routes, "/set_flag")?;
        }
        let bundle = routes.client_contract()?.plan(ClientTarget::Python)?;
        bundle.sync_dir(dir.0.join("server/python"))?;
        assert!(consumers::python()
            .current_dir(&dir.0)
            .env(
                "PYTHONPATH",
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .ok_or("workspace")?
                    .join("worth-devtools")
            )
            .env("REVISION", revision)
            .args(["-B", "-c", include_str!("feed.py")])
            .status()?
            .success());
        bundle.verify_dir(dir.0.join("output"))?;
    }
    Ok(())
}

#[test]
fn legacy_manifest_requires_a_fresh_directory_without_changing_old_files() -> Test {
    let dir = Output::new("legacy")?;
    let bundle = router("/flags")?
        .client_contract()?
        .plan(ClientTarget::Python)?;
    let path = dir.0.join(".worth-client-manifest.json");
    let module = dir.0.join("runtime.py");
    fs::write(&module, b"keep")?;
    for old in [json!({}), json!({"runtime.py": "a".repeat(64)})] {
        let raw = serde_json::to_vec(&old)?;
        fs::write(&path, &raw)?;
        for result in [bundle.verify_dir(&dir.0), bundle.sync_dir(&dir.0).map(drop)] {
            let message = result.err().ok_or("accepted legacy manifest")?.to_string();
            assert!(
                message.contains(&path.display().to_string())
                    && message.contains("legacy")
                    && message.contains("fresh directory"),
                "{message}"
            );
        }
        assert_eq!(fs::read(&path)?, raw);
        assert_eq!(fs::read(&module)?, b"keep");
        assert_eq!(fs::read_dir(&dir.0)?.count(), 2);
    }
    Ok(())
}
