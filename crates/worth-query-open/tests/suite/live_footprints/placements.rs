//! A principal keeps its id across changes of disclosure scope.
use std::sync::atomic::Ordering;
use worth_query_ops::OpsLiveExt;

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::ScopeKey;
use worth_query_host::{DisclosedEntity, GrantTarget, Pace, SnapshotRead};

use super::super::fixture::{grant, Seen, EDITOR, SCOPE, VIEWER};
use super::{apply, held, world, LedgerOp, Member, MembersByCode, World};

const OFFICE: ScopeKey = ScopeKey::__from_raw_storage(5);
const SHARED: ScopeKey = ScopeKey::__from_raw_storage(6);
const COLLIDING: ScopeKey = ScopeKey::__from_raw_storage(u64::MAX - 64);

#[test]
fn a_principal_moving_across_the_read_boundary_leaves_and_reenters_its_page() {
    // Ascending clusters, a return to a lower cluster, and a directory-only
    // round trip (COLLIDING and SCOPE both map to cluster zero).
    for (hidden, visible) in [(OFFICE, SHARED), (OFFICE, SCOPE), (COLLIDING, SCOPE)] {
        for replace in [false, true] {
            cross_boundary(hidden, visible, replace);
        }
    }
}

fn granted_world() -> World {
    let world = world();
    let World {
        home,
        editor,
        viewer,
        ..
    } = &world;
    for (label, scope) in [
        ("office", OFFICE),
        ("shared", SHARED),
        ("colliding", COLLIDING),
    ] {
        grant(
            home,
            (label, editor.principal()),
            EDITOR,
            GrantTarget::Scope(scope),
        );
    }
    grant(
        home,
        ("reader", viewer.principal()),
        VIEWER,
        GrantTarget::Scope(SHARED),
    );
    world
}

fn cross_boundary(hidden: ScopeKey, visible: ScopeKey, replace: bool) {
    let World { editor, viewer, .. } = granted_world();
    let placed = apply(
        &editor,
        vec![
            LedgerOp::PlaceMember {
                scope: None,
                who: editor.principal(),
                code: 1,
                rank: 7,
            },
            LedgerOp::PlaceMember {
                scope: None,
                who: viewer.principal(),
                code: 2,
                rank: 1,
            },
        ],
    )
    .members;
    let (member, other) = (placed[0], placed[1]);
    let query = || MembersByCode { code: 1 };
    let (mut page, calls) = held(viewer.live(query(), Pace::immediate()).unwrap());
    let (mut full, _) = held(editor.live(query(), Pace::immediate()).unwrap());
    let observe = |full_rows: &[DisclosedEntity<Member>],
                   viewer_rows: &[DisclosedEntity<Member>],
                   visible: bool,
                   rank| {
        let pin = editor.pin().unwrap();
        assert!(pin.exists(member).unwrap());
        let read = pin.row(member).unwrap();
        assert_eq!((read.code, read.rank), (1, 7));
        let restricted = viewer.pin().unwrap();
        let noise = restricted.row(other).unwrap();
        assert_eq!((noise.code, noise.rank), (2, rank));
        let ordered = pin.query(query()).unwrap();
        let fresh = restricted.query(query()).unwrap();
        let check = |source, rows: &[DisclosedEntity<Member>], expected: bool| {
            assert_eq!(
                rows.len(),
                usize::from(expected),
                "{source}, code-2 rank {rank}, replace={replace}"
            );
            for row in rows {
                assert_eq!(row.entity(), member.id());
                assert_eq!(row.value(Member::RANK).unwrap(), Disclosed::Present(7));
            }
        };
        check("editor ordered query", ordered.rows(), true);
        check("editor Live", full_rows, true);
        check("viewer ordered query", fresh.rows(), visible);
        check("viewer Live", viewer_rows, visible);
    };
    assert_eq!(page.poll(), Seen::Rows(1));
    assert_eq!(full.poll(), Seen::Rows(1));
    observe(full.rows(), page.rows(), true, 1);
    let mut actual = Vec::new();
    for (scope, rank, expected) in [
        (hidden, 2, Seen::Rows(0)),
        (visible, 3, Seen::Rows(1)),
        (COLLIDING, 4, Seen::Rows(0)),
        (OFFICE, 5, Seen::Quiet),
    ] {
        let before = page.stats();
        let mut ops = Vec::new();
        if replace {
            ops.push(LedgerOp::DeleteMember { row: member });
            ops.push(LedgerOp::PlaceMember {
                scope: Some(scope.get()),
                who: member.id(),
                code: 1,
                rank: 7,
            });
        } else {
            ops.push(LedgerOp::MoveMemberScope {
                row: member,
                scope: scope.get(),
            });
        }
        ops.push(LedgerOp::SetMemberRank {
            row: other,
            value: rank,
        });
        apply(&editor, ops);
        let frame = page.poll();
        full.poll();
        observe(full.rows(), page.rows(), expected == Seen::Rows(1), rank);
        assert_eq!(frame, expected, "{scope:?}, replace={replace}");
        let wakes = calls.swap(0, Ordering::SeqCst);
        actual.push(wakes);
        assert_eq!(page.stats().evaluations - before.evaluations, wakes);
        assert_eq!(page.poll(), Seen::Quiet);
    }
    assert_eq!(actual, super::predicates::wake_vector("scopeVector"));
}
