//! A unique key held by a row a previewing reader may not see never hides
//! a collision between rows it sees (S8): every holder of a claimed key
//! counts, wherever the hidden one falls among them.

use worth_query_decl::Ability;
use worth_query_host::{Conflict, GrantTarget};

use super::super::fixture::grant;
use super::{edit, fork, insert, is_unique_refusal, keyed, merge, on, slate, SlateOp};

#[test]
fn a_hidden_key_holder_never_hides_a_collision_between_seen_rows() {
    // Two rows the viewer reads both merge onto (1, 5); a row it may not
    // read holds (1, 5) in one twin and (1, 6) in the other.
    let twin = |hidden: i64| {
        let (home, merger) = slate();
        let mut rows = [(7, 7), (2, 1), (3, 2)].map(|(a, b)| insert(&merger, keyed(a, b, "row")));
        // The hidden holder sorts first, so a scan for the key's holders
        // meets it before either row the viewer reads.
        rows.sort_by_key(|row| row.id());
        let [held, ahead, behind] = rows;
        let feature = fork(&merger);
        on(&merger, feature, || {
            edit(
                &merger,
                vec![
                    SlateOp::SetSlotA {
                        row: ahead,
                        value: Some(1),
                    },
                    SlateOp::SetSlotB {
                        row: ahead,
                        value: Some(5),
                    },
                    SlateOp::SetSlotA {
                        row: behind,
                        value: Some(1),
                    },
                ],
            )
            .unwrap()
        });
        edit(
            &merger,
            vec![
                SlateOp::SetSlotB {
                    row: behind,
                    value: Some(5),
                },
                SlateOp::SetSlotA {
                    row: held,
                    value: Some(1),
                },
                SlateOp::SetSlotB {
                    row: held,
                    value: Some(hidden),
                },
            ],
        )
        .unwrap();
        let viewer = home
            .govern(|tx| tx.set_principal(b"viewer", true))
            .unwrap()
            .0;
        let reads = [Ability::Read, Ability::Merge];
        grant(
            &home,
            ("viewer@feature", viewer),
            &reads,
            GrantTarget::Branch(feature),
        );
        grant(
            &home,
            ("viewer@main", viewer),
            &reads,
            GrantTarget::Branch(worth_query_host::MAIN),
        );
        for (label, row) in [("ahead", ahead), ("behind", behind)] {
            grant(
                &home,
                (label, viewer),
                &[Ability::Read],
                GrantTarget::Entity(row.id()),
            );
        }
        let review = (home.session(viewer).unwrap().branches())
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap();
        assert!(
            matches!(review.conflicts(), [Conflict::Policy { .. }]),
            "{:?}",
            review.conflicts()
        );
        assert!(review.with_candidate(|_| Ok(())).is_err());
        let seen = format!("{:?}", review.conflicts());
        // The merge itself refuses in both twins.
        assert!(is_unique_refusal(&merge(&merger, feature).1.unwrap_err()));
        seen
    };
    assert_eq!(twin(5), twin(6));
}
