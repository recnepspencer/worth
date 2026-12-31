//! Tier-1 invariants for the pure `worth-query-host` userland runtime facade.
//! Full integration suites that construct homes live in `worth-query-open/tests`
//! and `worth-query-ops/tests`, keeping `worth-query-host` strictly decoupled
//! from both `worth-query-open` and `worth-query-ops` across normal, build, and dev.

use worth_query_decl::EntityId;
use worth_query_host::{Error, ErrorKind, Interruption, RefusalKind};

#[test]
fn host_error_is_opaque_eight_bytes_and_typed() {
    assert_eq!(std::mem::size_of::<Error>(), 8);
    let withheld = Error::release_unavailable();
    assert_eq!(withheld.category(), ErrorKind::Unavailable);
    assert_eq!(withheld.kind(), RefusalKind::Unavailable);
    assert_eq!(withheld.code(), "HOST_RELEASE_UNAVAILABLE");
    assert!(withheld.spec().s8_oracle_safe);
    assert_eq!(withheld.interruption(), None);

    let missing = Error::not_found_entity(EntityId::new(worth_id::TableId::new(1), 42, 0));
    assert_eq!(missing.category(), ErrorKind::NotFound);
    assert_eq!(missing.kind(), RefusalKind::NotFound);
    assert_eq!(
        missing.not_found(),
        Some(EntityId::new(worth_id::TableId::new(1), 42, 0))
    );
    assert_ne!(missing.interruption(), Some(Interruption::Storage));

    // Tick conversion delegates to the single authoritative owner in worth-home.
    let ts = worth_query_decl::Timestamp::from_unix_micros(12_345);
    assert_eq!(
        worth_query_host::try_tick_of(ts).map(worth_query_host::timestamp_of),
        Some(ts)
    );
    assert_eq!(
        worth_query_host::timestamp_of(worth_query_host::Tick::new(u64::MAX)),
        worth_query_decl::Timestamp::MAX
    );
}
