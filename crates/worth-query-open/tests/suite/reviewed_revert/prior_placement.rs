use super::*;

#[test]
fn choice_scope_drops_prior_placement_tokens() {
    use super::super::fixture::{grant, EDITED_ELSEWHERE};
    let (home, s, row) = start(&RamDisk::new());
    let [a, b] = EDITED_ELSEWHERE;
    let place = |scope: worth_query_decl::ScopeKey, n| {
        s.observe_publication(|session| {
            session.act(EditCad {
                batch: super::super::fixture::CadOps {
                    ops: vec![
                        CadOp::MovePartScope {
                            part: row,
                            scope: scope.get(),
                        },
                        CadOp::SetPartX { part: row, x: n },
                    ],
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
        .commit()
        .unwrap()
    };
    for (name, scope) in [("a", a), ("b", b)] {
        grant(
            &home,
            (name, s.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
    }
    let selected = place(a, 3);
    place(b, 4);
    let branches = s.branches();
    let mut r = branches
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let old = r
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Relation { .. }))
        .unwrap()
        .clone();
    r.resolve(&old, RestoreBefore).unwrap();
    assert!(r.resolve(&old, KeepCurrent).is_err());
    if let Some(field) = r
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        .cloned()
    {
        r.resolve(&field, KeepCurrent).unwrap();
    }
    let x = r.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
    let worth_query_host::LandingOutcome::Landed { receipt } = r.commit(None, None).unwrap() else {
        panic!("expected revert to land");
    };
    assert!(receipt.changed());
    assert_eq!(s.pin().unwrap().view(row).unwrap().x, x);
}

#[test]
fn reverting_creation_keeps_or_removes_the_later_aspect_with_its_row() {
    use super::super::fixture::{text, Drafted};
    let (_home, s, row) = start(&RamDisk::new());
    let birth = s.pin().unwrap().commit();
    s.act(EditCad {
        batch: super::super::fixture::CadOps {
            ops: vec![CadOp::SetDrafted {
                part: row,
                by: text("ada"),
            }],
        },
    })
    .unwrap();
    let b = s.branches();
    let land = |side| {
        let mut review = b
            .review(worth_query_host::ReviewTarget::Revert(birth))
            .unwrap();
        let [conflict] = review.conflicts() else {
            panic!("one lifecycle dispute")
        };
        assert!(matches!(
            conflict,
            worth_query_host::Conflict::Delete { .. }
        ));
        let conflict = conflict.clone();
        review.resolve(&conflict, side).unwrap();
        let exists = review.with_candidate(|v| v.exists(row)).unwrap();
        assert_eq!(exists, side == KeepCurrent);
        let worth_query_host::LandingOutcome::Landed { receipt } =
            review.commit(None, None).unwrap()
        else {
            panic!("expected revert to land");
        };
        receipt
    };
    assert!(!land(KeepCurrent).changed());
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(row).unwrap().name, text::<64>("plate"));
    let drafted = pin.aspect::<Drafted>(row).unwrap().unwrap();
    assert_eq!(drafted.decode().unwrap().by, text::<16>("ada"));
    assert!(land(RestoreBefore).changed());
    assert!(!s.pin().unwrap().exists(row).unwrap());
}
