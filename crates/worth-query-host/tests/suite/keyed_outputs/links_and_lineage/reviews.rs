//! A hidden account and manifest cannot change what a reviewer sees.
use super::*;
use worth_query_host::{BranchId, Resolutions};

fn deny(w: &World, key: &[u8], target: GrantTarget) {
    let gov = w.home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(key),
        w.s.principal(),
        Rights::of(VIEWER),
        target,
    ))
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
            .preview_merge(branch, &Resolutions::new())
            .unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    assert_eq!(review.landed(), Some([].as_slice()));
    assert_eq!(review.landed_edges(), Some([].as_slice()));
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
            let preview = w.s.branches().preview_merge(b, &Resolutions::new());
            assert!(matches!(
                preview,
                Err(Error::Relational(ref e))
                    if matches!(**e, worth_relational::Error::Naming("divergent emitted names"))
            ));
        }
        hidden(&w, b);
        let result =
            w.s.branches()
                .merge_branch(b, &Resolutions::new(), None, None);
        assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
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
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.set(w.manifest, Manifest::REVISION, 1)?;
            if block {
                d.relate::<Reserved>(w.manifest, id)?;
            }
            Ok(())
        })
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
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.set(w.manifest, Manifest::REVISION, 1)?;
            if block {
                d.relate::<Reserved>(w.manifest, id)?;
            }
            Ok(())
        })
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
                w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
                    d.relate::<Reserved>(w.manifest, id)
                })
                .and_then(Acted::executed)
                .unwrap();
            }
        }
        if duplicate {
            let preview = w.s.branches().preview_merge(b, &Resolutions::new());
            assert!(matches!(
                preview,
                Err(Error::Relational(ref e))
                    if matches!(**e, worth_relational::Error::Schema("ambiguous merged endpoint"))
            ));
        }
        manifest_hidden(&w, b, false);
        assert!(matches!(
            w.s.branches()
                .merge_branch(b, &Resolutions::new(), None, None),
            Err(Error::Authz(_))
        ));
    }
}

fn manifest_hidden(w: &World, b: BranchId, retracts: bool) {
    deny(w, b"manifest", GrantTarget::Entity(w.manifest.id()));
    let now = w.s.pin().unwrap();
    assert!(now.exists(w.owner).unwrap() && now.exists(w.order).unwrap());
    assert!(!now.exists(w.manifest).unwrap());
    let review =
        w.s.branches()
            .preview_merge(b, &Resolutions::new())
            .unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    assert_eq!(review.landed().unwrap().len(), usize::from(retracts));
    assert_eq!(
        review.landed_of::<Order>().unwrap().len(),
        usize::from(retracts)
    );
    assert_eq!(review.landed_edges(), Some([].as_slice()));
    deny(w, b"account", GrantTarget::Entity(w.owner.id()));
    empty_review(w, b);
}

#[test]
fn restoring_a_manifest_does_not_reinstate_a_hidden_reservation() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let b = w.fork();
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.set(w.manifest, Manifest::REVISION, 1)?;
        d.relate::<Reserved>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| d.delete(w.manifest))
        .and_then(Acted::executed)
        .unwrap();
    w.mode(0).unwrap();
    deny(&w, b"account", GrantTarget::Entity(w.owner.id()));
    let mut choices = Resolutions::new();
    let review = w.s.branches().preview_merge(b, &choices).unwrap();
    assert!(!review.conflicts().is_empty());
    for conflict in review.conflicts() {
        choices.choose(conflict, worth_query_host::Side::Source);
    }
    let review = w.s.branches().preview_merge(b, &choices).unwrap();
    assert_eq!(review.landed_of::<Manifest>().unwrap().len(), 1);
    assert_eq!(review.landed_edges(), Some([].as_slice()));
}

#[test]
fn a_reservation_cannot_reveal_a_holder_retired_in_a_hidden_scope() {
    let empty = reservation_preview(&[]);
    assert!(empty.conflicts().is_empty());
    for modes in [&[1, 0][..], &[1, 2, 0]] {
        let review = reservation_preview(modes);
        assert_eq!(review.conflicts(), empty.conflicts());
        assert_eq!(review.landed_values(), empty.landed_values());
        assert_eq!(review.landed_edges(), empty.landed_edges());
    }
}

fn reservation_preview(hidden_modes: &[u64]) -> worth_query_host::MergeReview {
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
    let relocate = |to| {
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.move_scope(w.owner, to)
        })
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
            .preview_merge(b, &Resolutions::new())
            .unwrap();
    let reservation = worth_query_host::LandedEdge {
        from: w.manifest.id(),
        relation: "shipping.reserved",
        to: source.id(),
        added: true,
    };
    assert_eq!(review.landed_edges(), Some([reservation].as_slice()));
    for id in retired {
        assert_ne!(id, source);
        let hidden = worth_query_host::Value::Entity(id.id());
        for row in review.landed_values().unwrap() {
            assert_ne!(row.after.as_ref().and_then(|f| f.value()), Some(&hidden));
        }
    }
    review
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
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.move_scope(w.owner, scope)
        })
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
    assert!(empty.conflicts().is_empty());
    for modes in [&[1, 0][..], &[1, 2, 0]] {
        let review = split_preview(modes);
        assert_eq!(review.conflicts(), empty.conflicts());
        assert_eq!(review.landed_values(), empty.landed_values());
        assert_eq!(review.landed_edges(), empty.landed_edges());
    }
}

fn split_preview(hidden_modes: &[u64]) -> worth_query_host::MergeReview {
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
    let relocate = |to| {
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.move_scope(w.owner, to)
        })
        .and_then(Acted::executed)
        .unwrap();
    };
    relocate(scope);
    for &mode in hidden_modes {
        w.mode(mode).unwrap();
    }
    relocate(SCOPE);
    deny(&w, b"old scope", GrantTarget::Scope(scope));
    w.s.branches()
        .preview_merge(b, &Resolutions::new())
        .unwrap()
}

#[test]
fn a_hidden_live_name_cannot_fail_a_visible_birth_preview() {
    let empty = shared_birth_preview(false);
    let hidden = shared_birth_preview(true);
    assert!(empty.conflicts().is_empty());
    assert_eq!(hidden.conflicts(), empty.conflicts());
    assert_eq!(hidden.landed_values(), empty.landed_values());
    assert_eq!(hidden.landed_edges(), empty.landed_edges());
}

fn shared_birth_preview(hidden_live: bool) -> worth_query_host::MergeReview {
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
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.set(w.order, Order::PRICE, 56)?;
        d.set(w.order, Order::MODE, 1)
    })
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.in_scope(scope);
        let account = d.insert(Account { code: 2 })?;
        d.insert(Order {
            account,
            mode: u64::from(hidden_live),
            price: 56,
        })?;
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap();
    deny(&w, b"hidden owner", GrantTarget::Scope(scope));
    w.s.branches()
        .preview_merge(b, &Resolutions::new())
        .unwrap()
}
