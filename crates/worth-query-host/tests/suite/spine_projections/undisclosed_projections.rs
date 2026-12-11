//! Projections stay inside the spine: a merge preview names only declared
//! fields, never a key's digest, and twin worlds differing only in a key
//! part a viewer may not read show that viewer the same preview, landing
//! and rows (S8).

use worth_query_decl::EntityRef;
use worth_query_host::{Ability, BranchId, Home, Resolutions, Session};

use super::{edit, fork, merge, on, principal, slate, text, Badge, Slate};

/// A world: its home, the merger's and a viewer's sessions, a badge keyed
/// by its open holder and hidden `code`, and the branch editing the two key
/// parts apart from `MAIN`.
struct World {
    _home: Home<Slate>,
    merger: Session<Slate>,
    viewer: Session<Slate>,
    badge: EntityRef<Badge>,
    feature: BranchId,
}

fn world(code: i64) -> World {
    let (home, merger) = slate();
    let viewer = principal(&home, "viewer", &[Ability::Read, Ability::Merge]);
    let viewer = home.session(viewer).unwrap();
    let (badge, _) = edit(&merger, |w| {
        w.insert(Badge {
            holder: 1,
            code,
            label: text("badge"),
        })
    })
    .unwrap();
    let feature = fork(&merger);
    on(&merger, feature, || {
        edit(&merger, |w| w.set(badge, Badge::CODE, code + 1)).unwrap();
    });
    edit(&merger, |w| w.set(badge, Badge::HOLDER, 2)).unwrap();
    World {
        _home: home,
        merger,
        viewer,
        badge,
        feature,
    }
}

/// What the viewer is shown of merging the feature branch, then of the
/// merged badge.
fn shown(world: &World) -> Vec<String> {
    let review = (world.viewer.branches())
        .preview_merge(world.feature, &Resolutions::new())
        .unwrap();
    let previewed = format!("{:?} {:?}", review.conflicts(), review.landed_values());
    let (conflicts, merged) = merge(&world.merger, world.feature);
    assert_eq!(conflicts, []);
    merged.unwrap();
    let row = world.viewer.pin().unwrap().row(world.badge).unwrap();
    let row = format!("{} {:?} {}", row.holder, row.code, row.label.as_str());
    vec![previewed, row]
}

#[test]
fn a_merge_preview_names_only_declared_fields() {
    let world = world(7);
    let review = (world.merger.branches())
        .preview_merge(world.feature, &Resolutions::new())
        .unwrap();
    let landed = review.landed_values().unwrap();
    assert!(!landed.is_empty());
    for row in landed {
        assert!(["holder", "code", "label"].contains(&row.field), "{row:?}");
    }
}

#[test]
fn twin_worlds_differing_in_a_hidden_key_part_show_a_viewer_the_same_merge() {
    let (one, two) = (world(7), world(9));
    let (seen_one, seen_two) = (shown(&one), shown(&two));
    assert!(seen_one[1].contains("Withheld"), "{seen_one:?}");
    assert_eq!(seen_one, seen_two);
}
