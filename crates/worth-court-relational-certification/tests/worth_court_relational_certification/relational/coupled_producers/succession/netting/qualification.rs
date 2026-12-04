//! C-14: a successor part's append touches report what superseding its
//! predecessor changed. The overlay certifies the live records.
use super::*;

#[test]
fn a_successor_parts_touches_include_its_superseded_rounds_and_their_inverses() {
    let seen = RefCell::new(None);
    run(false, &|world, execution, candidate| {
        birth_round(world, execution, candidate, &["x", "y"], "1")?;
        birth_round(world, execution, candidate, &["y"], "2")?;
        let touches = candidate
            .part_append_touches(execution, 0)?
            .touches()
            .to_vec();
        let prior = candidate
            .pin_chain(execution, 0)?
            .coupled_chain_overlay()
            .expect("chain pin")
            .records()
            .to_vec();
        *seen.borrow_mut() = Some((touches, prior));
        Ok(())
    })
    .unwrap();
    let (touches, prior) = seen.into_inner().unwrap();
    let kind = KindId(1);
    assert!(
        touches.contains(&ValidatedMutationTouch::CreateEntity { kind }),
        "{touches:?}"
    );
    assert!(
        touches.contains(&ValidatedMutationTouch::DeleteEntity { kind }),
        "the dropped x: {touches:?}"
    );
    assert_eq!(prior.len(), 1, "only the surviving y: {prior:?}");
    assert!(matches!(
        prior[0],
        worth_relational::facade::transactions::RecordRef::Entity(_)
    ));
}

/// The retraction certificate contains every live record the creation wrote.
#[test]
fn a_creating_chains_retraction_certificate_names_its_live_records() {
    let seen = RefCell::new(Vec::new());
    run(false, &|world, execution, candidate| {
        for value in ["1", "2", "3"] {
            let posture = birth(world, execution, &["x", "y"]);
            let mut batches = creates(&["x", "y"], value);
            let (x, y) = (target("x"), target("y"));
            batches[0] = batches[0].clone().push(link(
                "x-y",
                EntityReference::Created(x),
                EntityReference::Created(y),
            ));
            if candidate.continues_owned_route(0) {
                successor(execution, candidate, posture, batches)?;
            } else {
                candidate.append_publication(execution, posture, &none(), batches)?;
            }
            let prior = candidate
                .pin_chain(execution, 0)?
                .coupled_chain_overlay()
                .expect("chain pin")
                .records()
                .to_vec();
            let append = candidate
                .part_append_touches(execution, 0)?
                .touches()
                .to_vec();
            seen.borrow_mut().push((prior, append));
        }
        Ok(())
    })
    .unwrap();
    let (kind, link_kind) = (KindId(1), LINK);
    for (round, (prior, append)) in seen.into_inner().into_iter().enumerate() {
        use worth_relational::facade::transactions::RecordRef;
        assert_eq!(
            prior
                .iter()
                .filter(|record| matches!(record, RecordRef::Entity(_)))
                .count(),
            2
        );
        assert_eq!(
            prior
                .iter()
                .filter(|record| matches!(record, RecordRef::Relation(_)))
                .count(),
            1
        );
        // H-Q stays on the append touches of every successor round (C-14).
        let inverse = append.contains(&ValidatedMutationTouch::DeleteEntity { kind })
            && append.contains(&ValidatedMutationTouch::UnlinkRelation { kind: link_kind });
        assert_eq!(inverse, round > 0, "round {}: {append:?}", round + 1);
    }
}
