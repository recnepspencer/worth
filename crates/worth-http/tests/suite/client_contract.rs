use super::bank::*;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};
use worth_http::*;

mod consumers;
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
    assert!(matches!(
        routes.client_contract(),
        Err(ClientContractError::UnsupportedCodec {
            method: "POST",
            path: "/deposit",
            ..
        })
    ));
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
        Err(ClientContractError::UnsupportedShape {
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
    assert!(matches!(
        contract.plan(ClientTarget::TypeScript),
        Err(ClientContractError::LossyNumber {
            method: "GET",
            path: "/board",
            reason: "region"
        })
    ));
    contract.plan(ClientTarget::Python)?;
    contract.plan(ClientTarget::OpenApi)?;
    Ok(())
}

struct Output(PathBuf);
impl Output {
    fn new(name: &str) -> Test<Self> {
        let dir = std::env::temp_dir()
            .canonicalize()?
            .join(format!("worth-client-{name}-{}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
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
    assert_eq!(report.written.len(), 5);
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
    let diff = last.sync_dir(root)?;
    assert_eq!(diff.removed, ["routes/get_all_flags.ts"]);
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
    fs::write(dir.0.join("keep.ts"), "mine")?;
    let bundle = router("/flags")?
        .client_contract()?
        .plan(ClientTarget::TypeScript)?;
    let manifest = root.join(".worth-client-manifest.json");
    fs::write(&manifest, json!({"../keep.ts":"0".repeat(64)}).to_string())?;
    assert!(bundle.sync_dir(&root).is_err());
    assert!(bundle.verify_dir(&root).is_err());
    assert_eq!(fs::read_to_string(dir.0.join("keep.ts"))?, "mine");
    fs::remove_file(&manifest)?;
    fs::write(root.join("runtime.ts"), "mine")?;
    assert!(bundle.sync_dir(&root).is_err());
    assert_eq!(fs::read_to_string(root.join("runtime.ts"))?, "mine");
    assert_eq!(fs::read_dir(root)?.count(), 1);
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
fn manifest_addresses_the_exact_emitted_bytes_with_blake3() -> Test {
    let dir = Output::new("hash")?;
    let routes = WorthHttpRouter::<Bank>::new();
    let bundle = routes.client_contract()?.plan(ClientTarget::TypeScript)?;
    bundle.sync_dir(&dir.0)?;
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.0.join(".worth-client-manifest.json"))?)?;
    // Independent BLAKE3-256 vectors for the short entry point and multi-chunk runtime.
    assert_eq!(
        manifest.get("index.ts"),
        Some(&json!(
            "15ab5fb894d40f15b43228c7dc56af81474da7e97eb3d08d89af3eeeb5f5ace2"
        ))
    );
    assert_eq!(
        manifest.get("runtime.ts"),
        Some(&json!(
            "e5885a0c856ad03c5808d85cd41902e2366e343ec346005dac6430df5eb8b7a1"
        ))
    );
    Ok(())
}
