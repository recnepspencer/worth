//! Projections stay inside the spine (S8). A merge preview lists the
//! fields a merge lands, never a derived output; and twin worlds differing
//! only in a key part or producer input a viewer may not read show that
//! viewer the same preview, whether or not the hidden value makes the
//! merge collide on a key or refuse a producer. The merge itself still
//! refuses wherever the merged rows break a key or a producer.

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{BranchId, Home, Session};

use super::{
    edit, fork, is_unique_refusal, merge, on, principal, slate, text, Badge, Slate, SlateOp,
};

/// A world: its home, the merger's and a viewer's sessions, and the branch
/// a merge would take into `MAIN`.
struct World {
    _home: Home<Slate>,
    merger: Session<Slate>,
    viewer: Session<Slate>,
    feature: BranchId,
}

fn badge(session: &Session<Slate>, (holder, code): (i64, i64)) -> EntityRef<Badge> {
    edit(
        session,
        vec![SlateOp::InsertBadge {
            holder,
            code,
            label: text("badge"),
        }],
    )
    .unwrap()
    .0
    .badges[0]
}

/// A world whose badges `setup` places on `MAIN` before the fork, whose
/// feature branch `ahead` edits and whose `MAIN` `behind` edits.
fn world<B>(
    setup: impl FnOnce(&Session<Slate>) -> B,
    ahead: impl FnOnce(&Session<Slate>, &B),
    behind: impl FnOnce(&Session<Slate>, &B),
) -> World {
    let (home, merger) = slate();
    let viewer = principal(&home, "viewer", &[Ability::Read, Ability::Merge]);
    let viewer = home.session(viewer).unwrap();
    let placed = setup(&merger);
    let feature = fork(&merger);
    on(&merger, feature, || ahead(&merger, &placed));
    behind(&merger, &placed);
    World {
        _home: home,
        merger,
        viewer,
        feature,
    }
}

/// Everything `session` is told of previewing the feature branch's merge:
/// a refusal, or the conflicts and the rows it would land.
fn previewed(world: &World, session: &Session<Slate>) -> String {
    use worth_query_ops::OpsReadExt;
    let before = session.pin().unwrap();
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(world.feature));
    format!(
        "{:?}",
        review.map(|review| (
            review.conflicts().to_vec(),
            review.with_candidate(|p| p.diff_from(&before)).ok()
        ))
    )
}

#[test]
fn a_merge_preview_lists_the_landed_fields_and_no_derived_output() {
    let world = world(
        |merger| badge(merger, (1, 7)),
        |merger, row| {
            edit(
                merger,
                vec![SlateOp::SetBadgeCode {
                    row: *row,
                    value: 9,
                }],
            )
            .map(drop)
            .unwrap()
        },
        |merger, row| {
            edit(
                merger,
                vec![SlateOp::SetBadgeLabel {
                    row: *row,
                    value: text("main"),
                }],
            )
            .map(drop)
            .unwrap()
        },
    );
    use worth_query_decl::lowering::WorthRow;
    use worth_query_ops::OpsReadExt;
    let before = world.merger.pin().unwrap();
    let review = (world.merger.branches())
        .review(worth_query_host::ReviewTarget::Merge(world.feature))
        .unwrap();
    let diffs = review.with_candidate(|p| p.diff_from(&before)).unwrap();
    let badge_diff = diffs.iter().find(|r| r.row == Badge::ROW_NAME).unwrap();
    assert_eq!(
        badge_diff.kind,
        worth_query_host::ChangeKind::Updated {
            fields: vec![Badge::CODE.id(), Badge::SHARE.id()]
        }
    );
}

#[test]
fn twin_worlds_differing_in_a_hidden_key_part_show_a_viewer_the_same_merge() {
    let twin = |code: i64| {
        let world = world(
            |merger| badge(merger, (1, code)),
            |merger, row| {
                edit(
                    merger,
                    vec![SlateOp::SetBadgeCode {
                        row: *row,
                        value: code + 1,
                    }],
                )
                .map(drop)
                .unwrap()
            },
            |merger, row| {
                edit(
                    merger,
                    vec![SlateOp::SetBadgeHolder {
                        row: *row,
                        value: 2,
                    }],
                )
                .map(drop)
                .unwrap()
            },
        );
        let seen = previewed(&world, &world.viewer);
        let (conflicts, merged) = merge(&world.merger, world.feature);
        assert_eq!(conflicts, []);
        merged.unwrap();
        seen
    };
    assert_eq!(twin(7), twin(9));
}

#[test]
fn a_key_collision_on_a_hidden_part_never_reaches_a_viewer_preview() {
    // The branch moves a badge onto holder 1 while `MAIN` gives holder 1
    // code 5; the moved badge's hidden code is 5 in one twin, 6 in the other.
    let twin = |code: i64| {
        let world = world(
            |merger| badge(merger, (2, code)),
            |merger, moved| {
                edit(
                    merger,
                    vec![SlateOp::SetBadgeHolder {
                        row: *moved,
                        value: 1,
                    }],
                )
                .map(drop)
                .unwrap()
            },
            |merger, _| {
                badge(merger, (1, 5));
            },
        );
        let seen = previewed(&world, &world.viewer);
        (seen, merge(&world.merger, world.feature).1)
    };
    let ((colliding, refused), (apart, landed)) = (twin(5), twin(6));
    assert_eq!(colliding, apart);
    assert!(
        apart.contains(&format!("{:?}", Badge::HOLDER.id())),
        "{apart}"
    );
    // The merge itself enforces the key whoever may see it.
    assert!(is_unique_refusal(&refused.unwrap_err()));
    landed.unwrap();
}

#[test]
fn a_producer_refusal_on_a_hidden_input_never_reaches_a_viewer_preview() {
    // The merged badge holds (1, code): its share divides by zero when the
    // hidden code the branch writes is 1, and not when it is 3.
    let twin = |code: i64| {
        let world = world(
            |merger| badge(merger, (2, 5)),
            |merger, row| {
                edit(
                    merger,
                    vec![SlateOp::SetBadgeCode {
                        row: *row,
                        value: code,
                    }],
                )
                .map(drop)
                .unwrap()
            },
            |merger, row| {
                edit(
                    merger,
                    vec![SlateOp::SetBadgeHolder {
                        row: *row,
                        value: 1,
                    }],
                )
                .map(drop)
                .unwrap()
            },
        );
        let seen = previewed(&world, &world.viewer);
        let told = previewed(&world, &world.merger);
        let merged = (world.merger.branches()).merge_branch(world.feature, None, None);
        (seen, told, merged.map(drop))
    };
    let ((refusing, told, refused), (producing, _, landed)) = (twin(1), twin(3));
    assert_eq!(refusing, producing);
    // A merger who reads the code is told, and the merge refuses.
    assert!(told.contains("DivisionByZero"), "{told}");
    assert!(refused.is_err());
    landed.unwrap();
}
