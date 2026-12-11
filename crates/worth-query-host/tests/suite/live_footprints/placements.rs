//! A principal keeps its id across changes of disclosure scope.
use std::sync::atomic::Ordering;

use worth_query_host::{DisclosedEntity, GrantTarget, Pace, ScopeKey};

use super::super::fixture::{grant, Seen, EDITOR, SCOPE, VIEWER};
use super::{commit, held, world, Member, MembersByCode, World};

#[test]
fn a_principal_moving_across_the_read_boundary_leaves_and_reenters_its_page() {
    // Cross clusters in ascending order, then exercise the directory
    // alone (the two scopes map to cluster zero).
    let office = ScopeKey::new(5);
    let shared = ScopeKey::new(6);
    let colliding = ScopeKey::new(u64::MAX - 64);
    for (hidden, visible) in [(office, shared), (colliding, SCOPE)] {
        let World {
            home,
            editor,
            viewer,
            ..
        } = world();
        for (label, scope) in [
            ("office", office),
            ("shared", shared),
            ("colliding", colliding),
        ] {
            grant(
                &home,
                (label, editor.principal()),
                EDITOR,
                GrantTarget::Scope(scope),
            );
        }
        grant(
            &home,
            ("reader", viewer.principal()),
            VIEWER,
            GrantTarget::Scope(shared),
        );
        let (member, other) = commit(&editor, |w| {
            Ok((
                w.place_principal(editor.principal(), Member { code: 1, rank: 7 })?,
                w.place_principal(viewer.principal(), Member { code: 2, rank: 1 })?,
            ))
        });
        let query = || MembersByCode { code: 1 };
        let (mut page, calls) = held(viewer.live(query(), Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(1));
        assert_eq!(page.rows()[0].entity(), member.id());
        let mut actual = Vec::new();
        for (scope, rank, expected) in [
            (hidden, 2, Seen::Rows(0)),
            (visible, 3, Seen::Rows(1)),
            (colliding, 4, Seen::Rows(0)),
            (office, 5, Seen::Quiet),
        ] {
            let before = page.stats();
            commit(&editor, |w| {
                w.delete(member)?;
                w.in_scope(scope)
                    .place_principal(member.id(), Member { code: 1, rank: 7 })?;
                w.set(other, Member::RANK, rank)
            });
            let frame = page.poll();
            let fresh = viewer.pin().unwrap().query(query()).unwrap();
            let shown = |rows: &[DisclosedEntity<Member>]| {
                rows.iter()
                    .map(|r| (r.entity(), r.field(Member::RANK).cloned()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                shown(page.rows()),
                shown(fresh.rows()),
                "{scope:?}, {frame:?}"
            );
            assert_eq!(frame, expected, "{scope:?}");
            let wakes = calls.swap(0, Ordering::SeqCst);
            actual.push(wakes);
            assert_eq!(page.stats().evaluations - before.evaluations, wakes);
            assert_eq!(page.poll(), Seen::Quiet);
        }
        assert_eq!(actual, super::predicates::wake_vector("scopeVector"));
    }
}
