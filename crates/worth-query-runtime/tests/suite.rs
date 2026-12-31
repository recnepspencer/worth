//! Tier-1 invariants for `worth-query-runtime`: opaque 8-byte `Error` size,
//! S8 `RefusalSpec` preservation, and Verus-verified schedule claim transitions.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "behaviour tests fail loudly on unexpected outcomes"
)]

mod suite {
    mod refusal_rulings;
}

use worth_id::{EntityId, RefusalKind};
use worth_query_runtime::{
    admit_schedule_claim, release_schedule_claim, Error, ErrorKind, Interruption,
};

#[test]
fn opaque_error_is_exact_pointer_size() {
    assert_eq!(std::mem::size_of::<Error>(), std::mem::size_of::<usize>());
    assert_eq!(std::mem::size_of::<Error>(), 8);
}

#[test]
fn opaque_error_preserves_s8_spec_and_userland_kind() {
    let withheld = Error::release_unavailable();
    assert_eq!(withheld.kind(), ErrorKind::Unavailable);
    assert_eq!(withheld.code(), "HOST_RELEASE_UNAVAILABLE");
    assert_eq!(withheld.refusal_kind(), RefusalKind::Unavailable);
    assert!(withheld.spec().s8_oracle_safe);
    assert_eq!(withheld.spec().http_status, 403);

    let entity = EntityId::new(worth_id::TableId::new(1), 7, 0);
    let missing = Error::not_found_entity(entity);
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert_eq!(missing.not_found(), Some(entity));
    assert!(missing.spec().s8_oracle_safe);
    assert_eq!(missing.interruption(), None);

    let storage = Error::from(worth_store::Error::OutsideCoverage);
    assert_eq!(storage.interruption(), Some(Interruption::Storage));
}

#[test]
fn schedule_claim_kernel_is_exclusive_and_owner_precise() {
    assert!(admit_schedule_claim(false, false));
    assert!(!admit_schedule_claim(true, false));
    assert!(!admit_schedule_claim(false, true));
    assert!(release_schedule_claim(true, true));
    assert!(!release_schedule_claim(true, false));
    assert!(!release_schedule_claim(false, true));
}
