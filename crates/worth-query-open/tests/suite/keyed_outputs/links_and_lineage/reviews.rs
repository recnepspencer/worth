//! A hidden account and manifest cannot change what a reviewer sees.
use super::*;
use worth_query_decl::lowering::WorthRow;
use worth_query_host::{BranchId, EdgeChange, RowChange, SnapshotRead};
use worth_query_ops::OpsReadExt;

fn candidate_diffs(
    w: &World,
    review: &worth_query_host::ConflictReview<Shipping>,
) -> (Vec<RowChange>, Vec<EdgeChange>) {
    let before = w.s.pin().unwrap();
    review
        .with_candidate(|p| Ok((p.diff_from(&before)?, p.edge_diff_from(&before)?)))
        .unwrap()
}

fn deny(w: &World, key: &[u8], target: GrantTarget) {
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(key),
                w.s.principal(),
                Rights::of(VIEWER),
                target,
            ))
        })
        .unwrap();
}

fn hidden(w: &World, branch: BranchId) {
    deny(w, b"account", GrantTarget::Entity(w.owner.id()));
    deny(w, b"manifest", GrantTarget::Entity(w.manifest.id()));
    empty_review(w, branch);
}

fn empty_review(w: &World, branch: BranchId) {
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(branch))
            .unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    let (rows, edges) = candidate_diffs(w, &review);
    assert!(rows.is_empty(), "{rows:?}");
    assert!(edges.is_empty(), "{edges:?}");
}

#[test]
fn a_hidden_divergent_birth_is_private_until_admission() {
    for different in [false, true] {
        let w = setup_empty();
        let b = w.fork();
        w.mode(if different { 7 } else { 1 }).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.mode(1).unwrap();
        if different {
            let preview =
                w.s.branches()
                    .review(worth_query_host::ReviewTarget::Merge(b));
            assert!(matches!(
                preview.as_ref().map_err(worth_query_runtime::error_inner),
                Err(worth_query_runtime::ErrorInner::Relational(e))
                    if matches!(**e, worth_relational::Error::Naming("divergent emitted names"))
            ));
        }
        hidden(&w, b);
        let result = w.s.branches().merge_branch(b, None, None);
        assert!(
            matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{result:?}"
        );
    }
}

#[test]
fn a_hidden_split_refusal_does_not_change_the_landing() {
    for price in [53, 54] {
        let w = setup(&RamDisk::new());
        let b = w.fork();
        w.mode(2).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.price(price);
        hidden(&w, b);
    }
}

#[test]
fn a_hidden_target_reservation_does_not_reveal_a_blocked_retraction() {
    for block in [false, true] {
        let w = setup(&RamDisk::new());
        let id = packages(&w.s)[0];
        let b = w.fork();
        w.mode(0).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        let mut ops = vec![ShipOp::SetManifestRevision {
            manifest: w.manifest,
            revision: 1,
        }];
        if block {
            ops.push(ShipOp::RelateReserved {
                manifest: w.manifest,
                package: id,
            });
        }
        w.s.act(Run::fresh(Ship {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
        manifest_hidden(&w, b, true);
    }
}

#[test]
fn a_hidden_source_reservation_does_not_reveal_an_absent_package() {
    for block in [false, true] {
        let w = setup(&RamDisk::new());
        let id = packages(&w.s)[0];
        let b = w.fork();
        let mut ops = vec![ShipOp::SetManifestRevision {
            manifest: w.manifest,
            revision: 1,
        }];
        if block {
            ops.push(ShipOp::RelateReserved {
                manifest: w.manifest,
                package: id,
            });
        }
        w.s.act(Run::fresh(Ship {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.mode(0).unwrap();
        manifest_hidden(&w, b, false);
    }
}

#[test]
fn a_hidden_duplicate_endpoint_is_private_until_admission() {
    for duplicate in [false, true] {
        let w = setup_empty();
        let b = w.fork();
        for side in [b, MAIN] {
            w.s.branches().switch(side).unwrap();
            w.mode(1).unwrap();
            let id = packages(&w.s)[0];
            if side == b || duplicate {
                w.s.act(Run::fresh(Ship::one(ShipOp::RelateReserved {
                    manifest: w.manifest,
                    package: id,
                })))
                .and_then(Acted::executed)
                .unwrap();
            }
        }
        if duplicate {
            let preview =
                w.s.branches()
                    .review(worth_query_host::ReviewTarget::Merge(b));
            assert!(matches!(
                preview.as_ref().map_err(worth_query_runtime::error_inner),
                Err(worth_query_runtime::ErrorInner::Relational(e))
                    if matches!(**e, worth_relational::Error::Schema("ambiguous merged endpoint"))
            ));
        }
        manifest_hidden(&w, b, false);
        assert!(matches!(
            w.s.branches().merge_branch(b, None, None),
            Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    }
}

fn manifest_hidden(w: &World, b: BranchId, retracts: bool) {
    deny(w, b"manifest", GrantTarget::Entity(w.manifest.id()));
    let now = w.s.pin().unwrap();
    assert!(now.exists(w.owner).unwrap() && now.exists(w.order).unwrap());
    assert!(!now.exists(w.manifest).unwrap());
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    let (rows, edges) = candidate_diffs(w, &review);
    assert!(rows.iter().all(|r| r.row != Manifest::ROW_NAME));
    assert_eq!(
        rows.iter().filter(|r| r.row == Order::ROW_NAME).count(),
        usize::from(retracts)
    );
    assert!(
        edges
            .iter()
            .all(|e| e.from != w.manifest.id() && e.to != w.manifest.id()),
        "{edges:?}"
    );
    if !retracts {
        assert!(edges.is_empty(), "{edges:?}");
    }
    deny(w, b"account", GrantTarget::Entity(w.owner.id()));
    empty_review(w, b);
}

#[test]
fn restoring_a_manifest_does_not_reinstate_a_hidden_reservation() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let b = w.fork();
    w.s.act(Run::fresh(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::SetManifestRevision {
                manifest: w.manifest,
                revision: 1,
            },
            ShipOp::RelateReserved {
                manifest: w.manifest,
                package: id,
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::DeleteManifest {
        manifest: w.manifest,
    })))
    .and_then(Acted::executed)
    .unwrap();
    w.mode(0).unwrap();
    deny(&w, b"account", GrantTarget::Entity(w.owner.id()));
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let mut choices = review.clone_merge().unwrap();
    assert!(!review.conflicts().is_empty());
    for c in review
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        choices.resolve(c, worth_query_host::Side::Source).unwrap();
    }
    let review = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let (rows, edges) = candidate_diffs(&w, &review);
    assert_eq!(
        rows.iter().filter(|r| r.row == Manifest::ROW_NAME).count(),
        1
    );
    assert!(edges.is_empty(), "{edges:?}");
}

#[test]
fn a_reservation_cannot_reveal_a_holder_retired_in_a_hidden_scope() {
    let empty = reservation_preview(&[]);
    assert!(empty.0.is_empty());
    for modes in [&[1, 0][..], &[1, 2, 0]] {
        let review = reservation_preview(modes);
        assert_eq!(review, empty);
    }
}

fn reservation_preview(
    hidden_modes: &[u64],
) -> (
    Vec<worth_query_host::Conflict>,
    Vec<RowChange>,
    Vec<EdgeChange>,
) {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE, SCOPE};
    let w = setup_empty();
    let b = w.fork();
    w.mode(1).unwrap();
    let source = packages(&w.s)[0];
    w.reserve(source);
    w.s.branches().switch(MAIN).unwrap();
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &w.home,
        ("move", w.s.principal()),
        OWNER,
        GrantTarget::Scope(scope),
    );
    let relocate = |to: worth_query_decl::ScopeKey| {
        w.s.act(Run::fresh(Ship::one(ShipOp::MoveAccountScope {
            account: w.owner,
            scope: (to).get(),
        })))
        .and_then(Acted::executed)
        .unwrap();
    };
    relocate(scope);
    let mut retired = Vec::new();
    for &mode in hidden_modes {
        w.mode(mode).unwrap();
        retired.extend(packages(&w.s));
    }
    relocate(SCOPE);
    deny(&w, b"old scope", GrantTarget::Scope(scope));
    assert!(w.s.pin().unwrap().exists(w.owner).unwrap());
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    review
        .with_candidate(|p| {
            use worth_query_ops::OpsReadExt;
            assert!(p.edge::<Reserved>(w.manifest, source)?);
            for &id in &retired {
                assert_ne!(id, source);
                assert!(!p.exists(id)?);
            }
            Ok(())
        })
        .unwrap();
    let (rows, edges) = candidate_diffs(&w, &review);
    (review.conflicts().to_vec(), rows, edges)
}

#[test]
fn a_visible_source_birth_cannot_reveal_the_moved_targets_name() {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE};
    for mode in [1, 7] {
        let w = setup_empty();
        let b = w.fork();
        w.mode(1).unwrap();
        let source = packages(&w.s)[0];
        w.s.branches().switch(MAIN).unwrap();
        w.mode(mode).unwrap();
        let target = packages(&w.s)[0];
        assert_ne!(source, target);
        let scope = EDITED_ELSEWHERE[0];
        grant(
            &w.home,
            ("move", w.s.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
        w.s.act(Run::fresh(Ship::one(ShipOp::MoveAccountScope {
            account: w.owner,
            scope: (scope).get(),
        })))
        .and_then(Acted::executed)
        .unwrap();
        deny(&w, b"moved", GrantTarget::Scope(scope));
        assert!(!w.s.pin().unwrap().exists(target).unwrap());
        w.s.branches().switch(b).unwrap();
        assert!(w.s.pin().unwrap().exists(source).unwrap());
        w.s.branches().switch(MAIN).unwrap();
        empty_review(&w, b);
    }
}

#[test]
fn a_split_source_cannot_reveal_hidden_target_lineage() {
    let empty = split_preview(&[]);
    assert!(empty.0.is_empty());
    for modes in [&[1, 0][..], &[1, 2, 0]] {
        let review = split_preview(modes);
        assert_eq!(review, empty);
    }
}

fn split_preview(
    hidden_modes: &[u64],
) -> (
    Vec<worth_query_host::Conflict>,
    Vec<RowChange>,
    Vec<EdgeChange>,
) {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE, SCOPE};
    let w = setup_empty();
    let b = w.fork();
    w.mode(1).unwrap();
    w.mode(2).unwrap();
    w.s.branches().switch(MAIN).unwrap();
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &w.home,
        ("move", w.s.principal()),
        OWNER,
        GrantTarget::Scope(scope),
    );
    let relocate = |to: worth_query_decl::ScopeKey| {
        w.s.act(Run::fresh(Ship::one(ShipOp::MoveAccountScope {
            account: w.owner,
            scope: (to).get(),
        })))
        .and_then(Acted::executed)
        .unwrap();
    };
    relocate(scope);
    for &mode in hidden_modes {
        w.mode(mode).unwrap();
    }
    relocate(SCOPE);
    deny(&w, b"old scope", GrantTarget::Scope(scope));
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let (rows, edges) = candidate_diffs(&w, &review);
    (review.conflicts().to_vec(), rows, edges)
}

#[test]
fn a_hidden_live_name_cannot_fail_a_visible_birth_preview() {
    let empty = shared_birth_preview(false);
    let hidden = shared_birth_preview(true);
    assert!(empty.0.is_empty());
    assert_eq!(hidden, empty);
}

fn shared_birth_preview(
    hidden_live: bool,
) -> (
    Vec<worth_query_host::Conflict>,
    Vec<RowChange>,
    Vec<EdgeChange>,
) {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE};
    let w = setup_empty();
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &w.home,
        ("other", w.s.principal()),
        OWNER,
        GrantTarget::Scope(scope),
    );
    let b = w.fork();
    w.s.act(Run::fresh(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::SetOrderPrice {
                order: w.order,
                price: 56,
            },
            ShipOp::SetOrderMode {
                order: w.order,
                mode: 1,
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::SeedScopedOrder {
        scope: scope.get(),
        code: 2,
        mode: u64::from(hidden_live),
        price: 56,
    })))
    .and_then(Acted::executed)
    .unwrap();
    deny(&w, b"hidden owner", GrantTarget::Scope(scope));
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let (rows, edges) = candidate_diffs(&w, &review);
    (review.conflicts().to_vec(), rows, edges)
}
