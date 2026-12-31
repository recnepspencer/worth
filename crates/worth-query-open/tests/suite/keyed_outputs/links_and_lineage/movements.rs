use super::*;
use crate::suite::fixture::SCOPE;
use worth_query_host::BranchId;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

impl World {
    pub(super) fn fork(&self) -> BranchId {
        let b = self.s.branches().create("packing").unwrap();
        self.s.branches().switch(b).unwrap();
        b
    }
    pub(super) fn price(&self, value: u64) {
        self.s
            .act(Run::fresh(Ship::one(ShipOp::SetOrderPrice {
                order: self.order,
                price: value,
            })))
            .and_then(Acted::executed)
            .unwrap();
    }
    pub(super) fn reserve(&self, item: EntityRef<Package>) {
        self.s
            .act(Run::fresh(Ship {
                ops: worth_query_decl::BoundedVec::new(vec![
                    ShipOp::SetManifestItem {
                        manifest: self.manifest,
                        item: Some(item),
                    },
                    ShipOp::RelateReserved {
                        manifest: self.manifest,
                        package: item,
                    },
                ])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    fn land(&self, b: BranchId) {
        self.s.branches().merge_branch(b, None, None).unwrap();
    }
}

#[test]
fn partition_follows_the_disclosure_owner_of_each_package() {
    let w = setup(&RamDisk::new());
    let who = principal(&w.home, "viewer", VIEWER);
    let s = w.home.session(who).unwrap();
    let shown = s.pin().unwrap().partition::<Package>(SCOPE).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id().unwrap(), packages(&s)[0]);
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"deny"),
                who,
                Rights::of(VIEWER),
                GrantTarget::Entity(w.owner.id()),
            ))
        })
        .unwrap();
    assert!(s
        .pin()
        .unwrap()
        .partition::<Package>(SCOPE)
        .unwrap()
        .is_empty());
}

#[test]
fn a_pick_of_only_the_reference_and_edge_finds_the_local_slot() {
    let w = setup(&RamDisk::new());
    w.fork();
    w.mode(2).unwrap();
    let source = packages(&w.s)[0];
    w.reserve(source);
    let change = w.s.pin().unwrap().commit();
    w.s.branches().switch(MAIN).unwrap();
    w.mode(2).unwrap();
    let local = packages(&w.s)[0];
    assert_ne!(local, source);
    w.s.branches().cherry_pick(change).unwrap();
    let now = w.s.pin().unwrap();
    assert_eq!(now.row(w.manifest).unwrap().item, Some(local));
    assert!(now.edge::<Reserved>(w.manifest, local).unwrap());
}

#[test]
fn a_revived_birth_redirects_branch_references_to_the_retired_holder() {
    let w = setup_empty();
    let b = w.fork();
    w.mode(1).unwrap();
    let source = packages(&w.s)[0];
    w.reserve(source);
    w.s.branches().switch(MAIN).unwrap();
    w.mode(1).unwrap();
    let local = packages(&w.s)[0];
    assert_ne!(local, source);
    w.mode(0).unwrap();
    use worth_query_ops::OpsReadExt;
    let before = w.s.pin().unwrap();
    let source_pin = w.s.pin_at(worth_query_host::PinTarget::Branch(b)).unwrap();
    assert_eq!(source_pin.view(w.manifest).unwrap().item, Some(source));
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let (after_item, edges) = review
        .with_candidate(|p| Ok((p.view(w.manifest)?.item, p.edge_diff_from(&before)?)))
        .unwrap();
    assert_eq!(after_item, Some(local));
    assert!(
        edges
            .iter()
            .any(|e| e.kind == worth_query_host::EdgeChangeKind::Added
                && e.relation == "shipping.reserved"
                && e.from == w.manifest.id()
                && e.to == local.id()),
        "{edges:?}"
    );
    assert!(edges
        .iter()
        .all(|e| e.from != source.id() && e.to != source.id()));
    w.land(b);
    let now = w.s.pin().unwrap();
    assert_eq!(packages(&w.s), [local]);
    assert_eq!(now.row(w.manifest).unwrap().item, Some(local));
    assert!(now.edge::<Reserved>(w.manifest, local).unwrap());
}

#[test]
fn restoring_a_modified_manifest_rewrites_its_reference_and_edge() {
    let w = setup(&RamDisk::new());
    let b = w.fork();
    w.mode(2).unwrap();
    let source = packages(&w.s)[0];
    w.reserve(source);
    w.s.branches().switch(MAIN).unwrap();
    w.mode(2).unwrap();
    let local = packages(&w.s)[0];
    assert_ne!(source, local);
    w.s.act(Run::fresh(Ship::one(ShipOp::DeleteManifest {
        manifest: w.manifest,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let preview =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let mut choices = preview.clone_merge().unwrap();
    assert!(!preview.conflicts().is_empty());
    for c in preview
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        choices.resolve(c, worth_query_host::Side::Source).unwrap();
    }
    w.s.branches()
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
    let now = w.s.pin().unwrap();
    assert_eq!(now.row(w.manifest).unwrap().item, Some(local));
    assert!(now.edge::<Reserved>(w.manifest, local).unwrap());
}

#[test]
fn a_merge_preserves_the_split_between_the_original_and_merged_names() {
    let w = setup(&RamDisk::new());
    let parent =
        w.s.pin()
            .unwrap()
            .name_of(packages(&w.s)[0].id())
            .unwrap()
            .unwrap();
    let b = w.fork();
    w.mode(2).unwrap();
    w.mode(3).unwrap();
    let merged = packages(&w.s)[0];
    let lineage = w.s.pin().unwrap().lineage_of(merged).unwrap().unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::SetManifestRevision {
        manifest: w.manifest,
        revision: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    w.land(b);
    let now = w.s.pin().unwrap();
    assert_eq!(
        now.lineage_of(merged).unwrap().unwrap().parents,
        lineage.parents
    );
    assert_eq!(
        now.resolve_name(parent, NameSelection::Exact).unwrap(),
        ResolvedName::Exact(merged.id())
    );
}

#[test]
fn adopting_a_gesture_keeps_the_intermediate_split() {
    let w = setup(&RamDisk::new());
    let parent =
        w.s.pin()
            .unwrap()
            .name_of(packages(&w.s)[0].id())
            .unwrap()
            .unwrap();
    let g = w.s.begin_gesture().unwrap();
    for mode in [2, 3] {
        g.act(Run::fresh(Ship::one(ShipOp::SetOrderMode {
            order: w.order,
            mode,
        })))
        .and_then(Acted::executed)
        .unwrap();
    }
    g.adopt(None).unwrap();
    let merged = packages(&w.s)[0];
    assert_eq!(
        w.s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(merged.id())
    );
}

#[test]
fn a_weak_edge_survives_when_merged_inputs_restore_its_package() {
    weak_edge(true);
}

#[test]
fn a_weak_edge_detaches_when_merged_inputs_cancel_a_new_package() {
    weak_edge(false);
}

fn weak_edge(restore: bool) {
    let w = if restore {
        setup(&RamDisk::new())
    } else {
        setup_empty()
    };
    let b = w.fork();
    if restore {
        w.price(51);
    } else {
        w.mode(1).unwrap();
    }
    let id = packages(&w.s)[0];
    w.s.act(Run::fresh(Ship::one(ShipOp::RelateNote {
        manifest: w.manifest,
        package: id,
    })))
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    if restore {
        w.mode(0).unwrap();
    } else {
        w.price(52);
    }
    w.land(b);
    let now = w.s.pin().unwrap();
    assert_eq!(now.exists(id).unwrap(), restore);
    assert_eq!(now.edge::<Note>(w.manifest, id).unwrap(), restore);
}

#[test]
fn consecutive_splits_keep_the_other_side_and_both_grandchildren() {
    let w = setup(&RamDisk::new());
    let b = w.fork();
    w.mode(2).unwrap();
    let first = packages(&w.s);
    let part = w.s.pin().unwrap().name_of(first[0].id()).unwrap().unwrap();
    w.mode(8).unwrap();
    let leaves = packages(&w.s);
    assert_eq!(leaves[0], first[1]);
    w.s.branches().switch(MAIN).unwrap();
    w.price(60);
    w.land(b);
    assert_eq!(packages(&w.s), leaves);
    for (index, id) in [3, 4].into_iter().zip(&leaves[1..]) {
        assert_eq!(
            w.s.pin()
                .unwrap()
                .resolve_side::<Names, _>(part, Role::Side, &Side { index })
                .unwrap(),
            ResolvedName::Exact(id.id())
        );
    }
}

#[test]
fn restoring_the_manifest_keeps_its_edge_until_the_package_returns() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    w.s.act(Run::fresh(Ship::one(ShipOp::RelateReserved {
        manifest: w.manifest,
        package: id,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let b = w.fork();
    w.price(51);
    w.s.act(Run::fresh(Ship::one(ShipOp::SetManifestRevision {
        manifest: w.manifest,
        revision: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::DeleteManifest {
        manifest: w.manifest,
    })))
    .and_then(Acted::executed)
    .unwrap();
    w.mode(0).unwrap();
    assert!(packages(&w.s).is_empty());
    let preview =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(b))
            .unwrap();
    let mut choices = preview.clone_merge().unwrap();
    assert!(!preview.conflicts().is_empty());
    assert!(preview
        .conflicts()
        .iter()
        .all(|c| matches!(c, worth_query_host::Conflict::Delete { .. })));
    for c in preview
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        choices.resolve(c, worth_query_host::Side::Source).unwrap();
    }
    w.s.branches()
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
    let now = w.s.pin().unwrap();
    assert_eq!(now.row(w.manifest).unwrap().revision, 1);
    assert_eq!(now.row(id).unwrap().price, 51);
    assert!(now.edge::<Reserved>(w.manifest, id).unwrap());
}

#[test]
fn a_gesture_can_restore_then_split_a_retired_package() {
    let w = setup(&RamDisk::new());
    let whole = packages(&w.s)[0];
    let parent = w.s.pin().unwrap().name_of(whole.id()).unwrap().unwrap();
    w.mode(0).unwrap();
    let g = w.s.begin_gesture().unwrap();
    for mode in [1, 2] {
        g.act(Run::fresh(Ship::one(ShipOp::SetOrderMode {
            order: w.order,
            mode,
        })))
        .and_then(Acted::executed)
        .unwrap();
    }
    g.adopt(None).unwrap();
    let parts = packages(&w.s);
    assert_eq!(parts.len(), 2);
    let now = w.s.pin().unwrap();
    for (index, part) in [1, 2].into_iter().zip(parts) {
        assert_eq!(
            now.resolve_side::<Names, _>(parent, Role::Side, &Side { index })
                .unwrap(),
            ResolvedName::Exact(part.id())
        );
    }
}

#[test]
fn a_revived_slot_keeps_the_retired_identity_when_the_merged_plan_drops_its_name() {
    let w = setup_empty();
    let b = w.fork();
    w.mode(1).unwrap();
    let source = packages(&w.s)[0];
    w.reserve(source);
    w.s.branches().switch(MAIN).unwrap();
    w.mode(1).unwrap();
    let prior = packages(&w.s)[0];
    assert_ne!(prior, source);
    w.mode(0).unwrap();
    w.price(55);
    w.land(b);
    let now = w.s.pin().unwrap();
    assert_eq!(packages(&w.s), [prior]);
    assert_eq!(now.name_of(prior.id()).unwrap(), None);
    assert_eq!(now.row(w.manifest).unwrap().item, Some(prior));
    assert!(now.edge::<Reserved>(w.manifest, prior).unwrap());
}
