use super::bank::*;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};
use worth_http::*;

mod actions;
mod consumers;
mod feed;
mod records;
mod subscriptions;
mod wire_keys;

struct Page;
impl<Q: WorthQuery + Default> DescribableCodec<Q> for Page {
    fn query() -> Q {
        Q::default()
    }
}
impl<Q: WorthQuery + Default> QueryCodec<Q> for Page {
    const PAGE: Option<JsonPage<Q>> = Some(JsonPage::of::<Self>());
}

fn router(path: &'static str) -> Test<WorthHttpRouter<Bank>> {
    let mut routes = WorthHttpRouter::new();
    routes.query::<Owners, Page>("/owners")?;
    routes.query::<Flags, Page>(path)?;
    Ok(routes)
}

#[test]
fn contract_is_exactly_the_successful_mounts_in_canonical_order() -> Test {
    let a = router("/flags")?;
    let mut b = WorthHttpRouter::<Bank>::new();
    b.query::<Flags, Page>("/flags")?;
    b.query::<Owners, Page>("/owners")?;
    assert!(b.query::<Board, Json>("/owners").is_err());
    assert!(b.query::<Board, Page>("bad").is_err());
    let a = a.client_contract()?;
    let b = b.client_contract()?;
    assert_eq!(a.contract_digest(), b.contract_digest());
    for target in [
        ClientTarget::TypeScript,
        ClientTarget::Python,
        ClientTarget::OpenApi,
    ] {
        let bundle = a.plan(target)?;
        assert_eq!(bundle, b.plan(target)?);
        for body in bundle.files().values() {
            for hidden in ["region", "balance", "deposit", "bank.update", "Bearer "] {
                assert!(!body.contains(hidden), "{hidden}");
            }
        }
    }
    let api = a.plan(ClientTarget::OpenApi)?;
    let doc: Value = serde_json::from_str(api.files().get("openapi.json").ok_or("missing spec")?)?;
    assert_eq!(doc.get("openapi"), Some(&json!("3.1.0")));
    assert_eq!(
        doc.get("paths").and_then(Value::as_object).map(|p| p.len()),
        Some(2)
    );
    let schema=doc.pointer("/paths/~1owners/get/responses/200/content/application~1json/schema/items/properties/fields").ok_or("no fields")?;
    assert_eq!(
        schema,
        &json!({"type":"object","additionalProperties":false,"properties":{"owner":{"type":["string","null"]}},"required":["owner"]})
    );
    Ok(())
}

#[test]
fn partial_and_ambiguous_contracts_are_refused_before_emission() -> Test {
    let mut routes = router("/flags")?;
    routes.query::<Board, Json>("/custom")?;
    assert!(matches!(
        routes.client_contract(),
        Err(ClientContractError::UnsupportedCodec {
            method: "GET",
            path: "/custom",
            ..
        })
    ));
    let mut routes = router("/flags")?;
    routes.action::<Update, Json>("/deposit", |_, n| Ok(*n))?;
    let dir = Output::new("unsupported-action")?;
    assert!(matches!(
        routes
            .client_contract()
            .and_then(|contract| contract.plan(ClientTarget::Python))
            .map(|bundle| bundle.sync_dir(&dir.0)),
        Err(ClientContractError::UnsupportedCodec {
            method: "POST",
            path: "/deposit",
            ..
        })
    ));
    assert_eq!(fs::read_dir(&dir.0)?.count(), 0);
    let mut routes = router("/some-flags")?;
    routes.query::<Owners, Page>("/some_flags")?;
    assert!(matches!(
        routes.client_contract(),
        Err(ClientContractError::NameCollision {
            method: "GET",
            path: "/some_flags",
            ..
        })
    ));
    let mut routes = router("/owners-path")?;
    assert!(matches!(
        routes.client_contract(),
        Err(ClientContractError::NameCollision {
            path: "/owners-path",
            ..
        })
    ));
    routes = router("/flags")?;
    routes.grouped::<Board, Json>("/groups", worth_query_host::Pace::immediate())?;
    assert!(matches!(
        routes.client_contract(),
        Err(ClientContractError::UnsupportedCodec {
            method: "GET",
            path: "/groups",
            ..
        })
    ));
    Ok(())
}

#[test]
fn losslessness_depends_on_the_target_and_selected_fields() -> Test {
    let mut routes = router("/flags")?;
    routes.query::<Board, Page>("/board")?;
    let contract = routes.client_contract()?;
    contract.plan(ClientTarget::TypeScript)?;
    contract.plan(ClientTarget::Python)?;
    contract.plan(ClientTarget::OpenApi)?;
    Ok(())
}

struct Output(PathBuf, PathBuf);
impl Output {
    fn new(name: &str) -> Test<Self> {
        let dir = std::env::temp_dir()
            .canonicalize()?
            .join(format!("worth-client-{name}-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let output = dir.join("output");
        fs::create_dir(&output)?;
        Ok(Self(output, dir))
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.1));
    }
}

#[test]
fn sync_changes_only_affected_modules_and_verify_observes_real_bytes() -> Test {
    let dir = Output::new("sync")?;
    let root = &dir.0;
    let first = router("/all-flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    assert!(first.verify_dir(root).is_err());
    assert_eq!(fs::read_dir(root)?.count(), 0);
    let report = first.sync_dir(root)?;
    assert_eq!(report.written.len(), 8);
    first.verify_dir(root)?;
    let owner = root.join("routes/get_owners.ts");
    let manifest = root.join(".worth-client-manifest.json");
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for path in [&owner, &manifest] {
        fs::File::options()
            .write(true)
            .open(path)?
            .set_modified(old)?;
    }
    let stable = first.sync_dir(root)?;
    assert_eq!(stable.unchanged, report.written);
    assert!(stable.written.is_empty());
    assert_eq!(manifest.metadata()?.modified()?, old);
    let edited = router("/all_flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    let diff = edited.sync_dir(root)?;
    assert_ne!(diff.contract_digest, report.contract_digest);
    assert_eq!(diff.written, ["routes/get_all_flags.ts"]);
    assert_eq!(owner.metadata()?.modified()?, old);
    let handwritten = root.join("routes/custom.ts");
    fs::write(&handwritten, "mine")?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.query::<Owners, Page>("/owners")?;
    let last = routes.client_contract()?.plan(ClientTarget::TypeScript)?;
    let mut damaged = fs::read(&owner)?;
    *damaged.first_mut().ok_or("empty route")? = b'!';
    fs::write(&owner, &damaged)?;
    assert!(edited
        .verify_dir(root)
        .err()
        .ok_or("accepted one byte of drift")?
        .to_string()
        .contains("changed routes/get_owners.ts"));
    fs::remove_file(root.join("runtime.ts"))?;
    let drift = last
        .verify_dir(root)
        .err()
        .ok_or("accepted drift")?
        .to_string();
    for cause in [
        "changed routes/get_owners.ts",
        "extra routes/get_all_flags.ts",
        "missing runtime.ts",
    ] {
        assert!(drift.contains(cause), "{drift}");
    }
    assert_eq!(fs::read(&owner)?, damaged);
    fs::write(
        &owner,
        edited.files().get("routes/get_owners.ts").ok_or("owner")?,
    )?;
    let diff = last.sync_dir(root)?;
    assert_eq!(
        diff.removed,
        ["routes/get_all_flags.ts", "routes/live_all_flags.ts"]
    );
    assert!(!root.join("routes/get_all_flags.ts").exists());
    assert_eq!(fs::read_to_string(handwritten)?, "mine");
    last.verify_dir(root)?;
    Ok(())
}

#[test]
fn manifest_cannot_escape_or_clobber_handwritten_paths() -> Test {
    let dir = Output::new("escape")?;
    let root = dir.0.join("client");
    fs::create_dir(&root)?;
    let bundle = router("/flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    fs::write(root.join("runtime.ts"), "mine")?;
    assert!(bundle.sync_dir(&root).is_err());
    assert_eq!(fs::read_to_string(root.join("runtime.ts"))?, "mine");
    assert_eq!(fs::read_dir(&root)?.count(), 1);

    // A valid previous digest must not authorize a relative escape.
    fs::remove_file(root.join("runtime.ts"))?;
    bundle.sync_dir(&root)?;
    let manifest = root.join(".worth-client-manifest.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    let files = record
        .get_mut("files")
        .and_then(Value::as_object_mut)
        .ok_or("files")?;
    let hash = files.get("runtime.ts").ok_or("runtime")?.clone();
    files.insert("../keep.ts".into(), hash);
    let original = fs::read(root.join("runtime.ts"))?;
    fs::write(dir.0.join("keep.ts"), &original)?;
    fs::write(&manifest, serde_json::to_vec(&record)?)?;
    assert!(bundle.sync_dir(&root).is_err());
    assert!(bundle.verify_dir(&root).is_err());
    assert_eq!(fs::read(dir.0.join("keep.ts"))?, original);
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinks_in_current_and_retired_paths_abort_the_entire_sync() -> Test {
    use std::os::unix::fs::symlink;
    let dir = Output::new("symlink")?;
    let root = dir.0.join("client");
    fs::create_dir(&root)?;
    let bundle = router("/flags")?
        .client_contract()?
        .plan(ClientTarget::Python)?;
    symlink(&dir.0, root.join("types"))?;
    assert!(bundle.sync_dir(&root).is_err());
    assert_eq!(fs::read_dir(&root)?.count(), 1);
    fs::remove_file(root.join("types"))?;
    bundle.sync_dir(&root)?;
    let owner = root.join("routes/get_owners.py");
    fs::remove_file(&owner)?;
    symlink(root.join("runtime.py"), &owner)?;
    let empty = WorthHttpRouter::<Bank>::new()
        .client_contract()?
        .plan(ClientTarget::Python)?;
    assert!(empty.sync_dir(&root).is_err());
    assert!(owner.is_symlink());
    assert!(root.join("routes/get_flags.py").is_file());
    assert!(bundle.verify_dir(&root).is_err());
    Ok(())
}

#[test]
fn changed_owned_bytes_abort_replacement_and_retirement_before_any_write() -> Test {
    let dir = Output::new("handwritten")?;
    let root = &dir.0;
    let old = router("/all-flags")?
        .client_contract()?
        .plan(ClientTarget::Python)?;
    old.sync_dir(root)?;
    let name = "routes/get_all_flags.py";
    let manifest = root.join(".worth-client-manifest.json");
    let before = fs::read(&manifest)?;
    fs::write(root.join(name), "handwritten")?;
    fs::remove_file(root.join("__init__.py"))?;
    for path in ["/all_flags", "/other"] {
        let next = router(path)?
            .client_contract()?
            .plan(ClientTarget::Python)?;
        let err = next.sync_dir(root).err().ok_or("clobbered file")?;
        assert!(err.to_string().replace('\\', "/").contains(name), "{err}");
        assert_eq!(fs::read(&manifest)?, before);
        assert_eq!(fs::read(root.join(name))?, b"handwritten");
        assert!(!root.join("__init__.py").exists());
        assert!(!root.join("routes/get_other.py").exists());
        assert!(root.join("routes/live_all_flags.py").exists());
    }
    Ok(())
}

#[test]
fn only_literal_round_trippable_paths_mount() -> Test {
    for path in [
        "/sales\"report",
        "/a b",
        "/a/../b",
        "/%2e/foo",
        "//host",
        "/a`b",
        "/a\\b",
        "/a<b",
        "/ws",
    ] {
        assert!(router(path).is_err(), "{path}");
    }
    router("/sales-report/2026")?;
    Ok(())
}

#[test]
fn restart_adopts_only_exact_outputs_before_manifest_publication() -> Test {
    let dir = Output::new("interrupted")?;
    let root = &dir.0;
    let original = router("/all-flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    let next = router("/all_flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    fs::create_dir_all(root.join("routes"))?;
    fs::create_dir_all(root.join(".worth-client-sync"))?;
    let path = "routes/get_all_flags.ts";
    for bundle in [original, next] {
        fs::write(root.join(path), bundle.files().get(path).ok_or("route")?)?;
        assert!(bundle.sync_dir(root)?.unchanged.iter().any(|n| n == path));
        bundle.verify_dir(root)?;
    }
    Ok(())
}

#[test]
fn simultaneous_startup_syncs_publish_one_whole_revision() -> Test {
    let first = router("/all-flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    let second = router("/all_flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    let dir = Output::new("race")?;
    for attempt in 0..32 {
        let root = dir.0.join(format!("client-{attempt}"));
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| -> Test {
            let other = scope.spawn(|| {
                barrier.wait();
                first.sync_dir(&root)
            });
            barrier.wait();
            second.sync_dir(&root)?;
            other.join().map_err(|_| "writer failed")??;
            Ok(())
        })?;
        assert_ne!(
            first.verify_dir(&root).is_ok(),
            second.verify_dir(&root).is_ok()
        );
    }
    Ok(())
}
