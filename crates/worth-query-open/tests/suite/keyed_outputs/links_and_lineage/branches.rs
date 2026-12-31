//! A source can introduce a new holder or converge on an existing slot.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[test]
fn a_branch_link_follows_the_emitted_identity_when_merged() {
    branch_link(false);
}

#[test]
fn concurrent_split_rewrites_both_edge_halves_and_the_typed_reference() {
    branch_link(true);
}

fn branch_link(concurrent: bool) {
    let w = setup(&RamDisk::new());
    let s = &w.s;
    let branch = s.branches().create("packing").unwrap();
    s.branches().switch(branch).unwrap();
    w.mode(2).unwrap();
    let id = packages(s)[0];
    let name = s.pin().unwrap().name_of(id.id()).unwrap().unwrap();
    s.act(Run::fresh(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::SetManifestItem {
                manifest: w.manifest,
                item: Some(id),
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
    s.branches().switch(MAIN).unwrap();
    s.act(Run::fresh(Ship::one(ShipOp::SetManifestRevision {
        manifest: w.manifest,
        revision: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let target = if concurrent {
        w.mode(2).unwrap();
        let other = packages(s)[0];
        assert_ne!(other, id);
        other
    } else {
        id
    };
    let preview = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(branch))
        .unwrap();
    assert!(!preview.fast_forward());
    assert!(preview.conflicts().is_empty());
    s.branches().merge_branch(branch, None, None).unwrap();
    let pin = s.pin().unwrap();
    let landed = packages(s)[0];
    assert_eq!(landed, target);
    assert_eq!(pin.row(w.manifest).unwrap().item, Some(landed));
    assert_eq!(
        pin.neighbors_in::<Reserved>(landed, 5)
            .unwrap()
            .rows()
            .count(),
        1
    );
    assert!(pin.edge::<Reserved>(w.manifest, landed).unwrap());
    assert_eq!(pin.name_of(landed.id()).unwrap(), Some(name));
}

#[test]
fn a_weak_link_to_a_package_already_retracted_on_the_target_detaches() {
    merge_after_retraction(false);
}

#[test]
fn a_strong_link_to_a_package_already_retracted_on_the_target_refuses() {
    merge_after_retraction(true);
}

fn merge_after_retraction(strong: bool) {
    let w = setup(&RamDisk::new());
    let s = &w.s;
    let id = packages(s)[0];
    let branch = s.branches().create("receipt").unwrap();
    s.branches().switch(branch).unwrap();
    s.act(Run::fresh(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::SetManifestRevision {
                manifest: w.manifest,
                revision: 9,
            },
            if strong {
                ShipOp::RelateReserved {
                    manifest: w.manifest,
                    package: id,
                }
            } else {
                ShipOp::RelateNote {
                    manifest: w.manifest,
                    package: id,
                }
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    w.mode(0).unwrap();
    let before = s.pin().unwrap();
    let result = s.branches().merge_branch(branch, None, None);
    let now = s.pin().unwrap();
    if strong {
        assert!(result.is_err());
        assert_eq!(before.commit(), now.commit());
        assert_eq!(now.row(w.manifest).unwrap().revision, 0);
    } else {
        result.unwrap();
        assert_eq!(now.row(w.manifest).unwrap().revision, 9);
        assert!(!now.edge::<Note>(w.manifest, id).unwrap());
        w.mode(1).unwrap();
        assert!(!s.pin().unwrap().edge::<Note>(w.manifest, id).unwrap());
    }
}
