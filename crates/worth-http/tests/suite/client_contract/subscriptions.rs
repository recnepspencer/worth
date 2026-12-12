use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::EntityRef;
use worth_query_host::{Grouped, Live, Pace, MAIN};

impl GroupCodec<Board> for Page {
    type Key = EntityRef<Customer>;
    const KEY: JsonGroupKey<Self::Key> = JsonGroupKey::scalar();
    fn group<P>(live: Live<P, Board>) -> Live<P, Board, Grouped<Self::Key>> {
        live.group_by(Account::OWNER).fold(Account::BALANCE)
    }
}

// A boolean-only action exercises noUnusedLocals without an integer import.
#[derive(Deserialize, Serialize)]
struct Change {
    enabled: bool,
}

impl ActionCodec<Update> for Change {
    type Input = Self;
    type Output = Self;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}

impl DescribableActionCodec<Update> for Change {
    fn input() -> JsonRecord<Self> {
        JsonRecord::<Self>::default().boolean("enabled", |value| &value.enabled)
    }
    fn output() -> JsonRecord<Self> {
        Self::input()
    }
}

pub(super) fn bank(
    world: &World,
    group: &'static str,
    file: &'static str,
) -> Test<WorthHttpRouter<Bank>> {
    let mut routes = actions::bank(world)?;
    let account = world.account;
    routes.grouped::<Board, Page>(group, Pace::immediate())?;
    routes.blob::<Update, _, _, _>(
        file,
        BlobTarget::Fixed(MAIN, account),
        Account::FILE,
        [4; 32],
    )?;
    routes.action::<Update, Change>("/change", move |draft, change| {
        draft.set(account, Account::CLASS, change.enabled.then_some(true))?;
        draft.set(account, Account::BALANCE, i64::MAX - 1)?;
        Ok(Change {
            enabled: change.enabled,
        })
    })?;
    Ok(routes)
}

#[test]
fn live_and_blob_edits_replace_only_their_own_modules() -> Test {
    let world = open()?;
    for (target, ext) in [
        (ClientTarget::TypeScript, "ts"),
        (ClientTarget::Python, "py"),
    ] {
        let dir = Output::new(&format!("streams-{ext}"))?;
        let first = bank(&world, "/by-owner", "/my-file")?
            .client_contract()?
            .plan(target)?;
        let initial = first.sync_dir(&dir.0)?;
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        for path in first.files().keys() {
            fs::File::options()
                .write(true)
                .open(dir.0.join(path))?
                .set_modified(old)?;
        }
        let mut previous = initial.contract_digest;
        for (file, changed) in [("/my-file", "live_by_owner"), ("/my_file", "media_my_file")] {
            let next = bank(&world, "/by_owner", file)?
                .client_contract()?
                .plan(target)?;
            assert!(next.verify_dir(&dir.0).is_err());
            let report = next.sync_dir(&dir.0)?;
            assert_ne!(report.contract_digest, previous);
            previous = report.contract_digest;
            assert_eq!(report.written, [format!("routes/{changed}.{ext}")]);
            assert!(report.removed.is_empty());
            for stable in ["get_flags", "post_flags", "live_flags"] {
                let path = format!("routes/{stable}.{ext}");
                assert!(report.unchanged.contains(&path));
                assert_eq!(dir.0.join(path).metadata()?.modified()?, old);
            }
            next.verify_dir(&dir.0)?;
        }
    }
    Ok(())
}

#[test]
fn openapi_separates_group_only_subscriptions_from_http_operations() -> Test {
    let world = open()?;
    let spec = bank(&world, "/by-owner", "/file")?
        .client_contract()?
        .plan(ClientTarget::OpenApi)?;
    let spec: Value = serde_json::from_str(spec.files().get("openapi.json").ok_or("spec")?)?;
    assert!(spec.pointer("/paths/~1by-owner").is_none());
    assert_eq!(spec.pointer("/x-worth-live/endpoint"), Some(&json!("/ws")));
    let live = spec
        .pointer("/x-worth-live/subscriptions")
        .ok_or("subscriptions")?;
    assert_eq!(
        live.pointer("/live_flags/send/oneOf/0/properties/Subscribe/properties/path/const"),
        Some(&json!("/flags"))
    );
    let patch = live.pointer("/live_flags/receive/oneOf/1/properties/Delta/properties/changes/items/oneOf/2/properties/Update/properties/patch").ok_or("patch")?;
    assert!(patch.get("required").is_none());
    assert_eq!(
        patch.pointer("/properties/class/type"),
        Some(&json!(["boolean", "null"]))
    );
    assert_eq!(live.pointer("/live_by_owner/receive/oneOf/0/properties/Reset/properties/page/items/properties/count/maximum"),Some(&json!(u64::MAX)));
    let file = spec.pointer("/paths/~1file").ok_or("blob")?;
    assert!(file
        .pointer("/get/responses/206/headers/Content-Range")
        .is_some());
    assert!(file
        .pointer("/post/responses/201/headers/Upload-Token")
        .is_some());
    assert!(file
        .pointer("/post/requestBody/content/multipart~1form-data/schema/properties/file")
        .is_some());
    Ok(())
}

#[test]
fn opaque_resolvers_and_custom_keys_refuse_before_sync_and_wide_keys_require_python() -> Test {
    let world = open()?;
    let dir = Output::new("invalid-mount")?;
    let account = world.account;
    let mut routes = actions::bank(&world)?;
    routes.blob::<Update, _, _, _>(
        "/file",
        BlobTarget::Custom(Box::new(move |_| Ok((MAIN, account)))),
        Account::FILE,
        [4; 32],
    )?;
    let sync = |routes: &WorthHttpRouter<Bank>| {
        routes
            .client_contract()
            .and_then(|c| c.plan(ClientTarget::TypeScript))
            .map(|b| b.sync_dir(&dir.0))
    };
    assert!(matches!(
        sync(&routes),
        Err(Error::UnsupportedCodec { path: "/file", .. })
    ));
    let mut routes = actions::bank(&world)?;
    routes.grouped::<Flags, Page>("/custom", Pace::immediate())?;
    assert!(matches!(
        sync(&routes),
        Err(Error::UnsupportedCodec {
            path: "/custom",
            ..
        })
    ));
    let mut routes = actions::bank(&world)?;
    routes.grouped::<Owners, Page>("/regions", Pace::immediate())?;
    assert!(matches!(
        sync(&routes),
        Err(Error::LossyNumber {
            method: "WS",
            path: "/regions",
            reason: "key"
        })
    ));
    routes.client_contract()?.plan(ClientTarget::Python)?;
    routes.client_contract()?.plan(ClientTarget::OpenApi)?;
    assert_eq!(fs::read_dir(&dir.0)?.count(), 0);
    Ok(())
}

impl GroupCodec<Flags> for Page {
    type Key = i64;
    const KEY: JsonGroupKey<i64> = JsonGroupKey::custom(|k| Ok(json!(k.to_string())));
    fn group<P>(live: Live<P, Flags>) -> Live<P, Flags, Grouped<i64>> {
        live.group_by(Account::REGION).fold(Account::BALANCE)
    }
}
impl GroupCodec<Owners> for Page {
    type Key = i64;
    const KEY: JsonGroupKey<i64> = JsonGroupKey::scalar();
    fn group<P>(live: Live<P, Owners>) -> Live<P, Owners, Grouped<i64>> {
        live.group_by(Account::REGION).fold(Account::BALANCE)
    }
}
