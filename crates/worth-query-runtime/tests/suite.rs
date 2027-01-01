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
fn opaque_error_preserves_s8_spec_kind_and_typed_details() {
    let withheld = Error::release_unavailable();
    assert_eq!(withheld.category(), ErrorKind::Unavailable);
    assert_eq!(withheld.code(), "HOST_RELEASE_UNAVAILABLE");
    assert_eq!(withheld.kind(), RefusalKind::Unavailable);
    assert_eq!(withheld.kind(), withheld.spec().kind);
    assert!(withheld.spec().s8_oracle_safe);
    assert_eq!(withheld.spec().http_status, 403);

    let entity = EntityId::new(worth_id::TableId::new(1), 7, 0);
    let missing = Error::not_found_entity(entity);
    assert_eq!(missing.category(), ErrorKind::NotFound);
    assert_eq!(missing.kind(), RefusalKind::NotFound);
    assert_eq!(missing.not_found(), Some(entity));
    assert!(missing.spec().s8_oracle_safe);
    assert_eq!(missing.interruption(), None);

    // Non-Authz variants of worth_authz::Error must preserve their spec().kind,
    // never collapsing Validation / Approval / Protection / Unavailable into Authz/Unauthorized.
    let authz_validation = Error::from(worth_authz::Error::ZeroLimit);
    assert_eq!(authz_validation.kind(), authz_validation.spec().kind);
    assert_eq!(authz_validation.kind(), RefusalKind::Validation);
    assert_eq!(authz_validation.category(), ErrorKind::Invalid);

    let authz_protection = Error::from(worth_authz::Error::DirectWriteForbidden {
        branch: worth_id::BranchId::new(1),
    });
    assert_eq!(authz_protection.kind(), authz_protection.spec().kind);
    assert_eq!(authz_protection.kind(), RefusalKind::Protection);

    let authz_unavail = Error::from(worth_authz::Error::TraversalBudgetExceeded { budget: 16 });
    assert_eq!(authz_unavail.kind(), authz_unavail.spec().kind);
    assert_eq!(authz_unavail.kind(), RefusalKind::Unavailable);
    assert_eq!(authz_unavail.category(), ErrorKind::Unavailable);

    let storage = Error::from(worth_store::Error::OutsideCoverage);
    assert_eq!(storage.interruption(), Some(Interruption::Storage));

    let defect =
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::ProducerDefect {
            producer: "shop.cost",
            subject: entity,
            defect: worth_relational::ProducerDefect::Undeclared,
        });
    assert_eq!(
        defect.producer_defect(),
        Some((
            "shop.cost",
            entity,
            worth_relational::ProducerDefect::Undeclared
        ))
    );

    let reach =
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::ReachIncomplete {
            reach: "stock.next",
            limit: worth_relational::TraversalLimit::Depth,
        });
    assert_eq!(
        reach.reach_incomplete(),
        Some(("stock.next", worth_relational::TraversalLimit::Depth))
    );

    let order =
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::ProducerOrder {
            problem: worth_relational::OrderProblem::Cycle,
            path: Box::new([]),
        });
    assert_eq!(
        order.producer_order(),
        Some((worth_relational::OrderProblem::Cycle, [].as_slice()))
    );

    let schema = worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Schema {
        producer: "shop.rank",
        root: "shop.part",
    });
    assert_eq!(
        schema.missing_ranked_footprint(),
        Some(("shop.rank", "shop.part"))
    );

    let head = worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::HeadMoved {
        branch: worth_id::BranchId::new(9),
        heads: None,
    });
    assert_eq!(head.head_moved_branch(), Some(worth_id::BranchId::new(9)));

    let commit = worth_id::CommitId::from_bytes([3; 32]);
    let stale = Error::snapshot_stale(commit);
    assert_eq!(stale.snapshot_stale_commit(), Some(commit));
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
