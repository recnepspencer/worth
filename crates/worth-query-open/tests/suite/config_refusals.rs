//! A home refuses to open on a configuration that would leave a declared
//! protection silently refusing or open, never at its first use: a step-up
//! action no issuer is bound to, or a reveal policy that trusts none.

use crate::suite::fixture::cad;
use crate::suite::fixture::sized;
use worth_query_host::Error;
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, config, Cad, HOME};

fn refusal(config: HomeConfig) -> Option<Error> {
    cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()
    .err()
}

#[test]
fn a_step_up_action_left_unbound_refuses_the_open() {
    let unbound = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    assert!(matches!(
        refusal(unbound).map(worth_query_runtime::error_into_inner),
        Some(worth_query_runtime::ErrorInner::Unsupported {
            item: "cad.invoice",
            ..
        })
    ));
    assert!(refusal(config()).is_none());
}

#[test]
fn a_reveal_policy_trusting_no_issuer_refuses_the_open() {
    let policy = worth_query_decl::AuthChallengePolicy::new(60_000_000);
    assert!(matches!(
        refusal(config().fresh_auth(policy)).map(worth_query_runtime::error_into_inner),
        Some(worth_query_runtime::ErrorInner::Unsupported {
            item: "fresh_auth",
            ..
        })
    ));
}

#[test]
fn store_settings_are_validated_before_a_host_creates_media() {
    use super::fixture::Drive;

    use worth_query_open::{Media, StoragePolicy};
    for invalid in [
        StoragePolicy {
            segment_bytes: 4095,
            ..Default::default()
        },
        StoragePolicy {
            blob_segment_bytes: 127 << 10,
            ..Default::default()
        },
        StoragePolicy {
            blob_batch_bytes: 63 << 10,
            ..Default::default()
        },
        StoragePolicy {
            blob_compaction_dead_percent: 101,
            ..Default::default()
        },
    ] {
        let disk = RamDisk::new();
        let cfg = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])).storage(invalid);
        assert!(
            matches!(sized(worth_query_open::HomeBuilder::<Drive>::new(RamMedia::new(&disk), cfg)).open(),
            Err(ref __e) if __e.code() == "STORE_INVALID_CONFIG")
        );
        assert!(RamMedia::new(&disk).list("").unwrap().is_empty());
    }
}

#[test]
fn private_and_shared_caches_preserve_store_policy_on_reopen() {
    use super::fixture::{issuer, principal, Invoice, EDITOR};
    use worth_query_open::{BatchingPolicy, SharedCachePool, StorageCache, StoragePolicy};
    use worth_query_ops::StorageBudgetEnvelope;

    let disk = RamDisk::new();
    let pool = SharedCachePool::new(StorageBudgetEnvelope::default());
    let budget = StorageBudgetEnvelope::new(8 << 20, 1 << 20, 2 << 20, 1 << 20).unwrap();
    let policy = BatchingPolicy::default().with_admission(1, 1).unwrap();
    let storage = StoragePolicy {
        batching: policy,
        blob_batch_bytes: 64 << 10,
        cache: StorageCache::Private(budget),
        ..Default::default()
    };
    let cfg = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .action_issuer::<Invoice, _>(issuer())
        .storage(storage.clone());
    {
        let (home, _) = cad(worth_query_open::HomeBuilder::<Cad>::new(
            RamMedia::new(&disk),
            cfg.clone(),
        ))
        .open()
        .unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).storage_budget(),
            budget
        );
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let mut upload = session.blob_writer().unwrap();
        upload.push(&vec![9; 64 << 10]).unwrap();
        assert_eq!(upload.durable_len(), 64 << 10);
        upload.abort().unwrap();
        drop(session);
        home.close().unwrap();
    }
    // A single-record batch cannot combine the incarnation with an action.
    let (home, report) = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&disk),
        cfg.storage(StoragePolicy {
            cache: StorageCache::Shared(pool.clone()),
            ..storage
        }),
    ))
    .open()
    .unwrap();
    assert!(report.writer_active);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).storage_budget(),
        pool.envelope()
    );
}

#[test]
fn conflicting_live_retry_limits_refuse_before_media_creation() {
    use worth_query_open::{DeliveryPolicy, Media};
    let disk = RamDisk::new();
    let defaults = DeliveryPolicy::default();
    let cfg = config().delivery(DeliveryPolicy {
        live_retry_initial: defaults.live_retry_cap,
        live_retry_cap: defaults.live_retry_initial,
        ..defaults
    });
    assert!(matches!(
        cad(worth_query_open::HomeBuilder::<Cad>::new(RamMedia::new(&disk), cfg)).open(),
        Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
    ));
    assert!(RamMedia::new(&disk).list("").unwrap().is_empty());
}
