use super::*;

#[test]
fn scope_epoch_or_changed_fold_retires_relation_references_but_keeps_field_references() {
    // A fold reads the whole relation. Either moving the disclosure
    // epoch or changing its answer breaks that reference.
    for (retired, joins) in [(false, false), (false, true), (true, false), (true, true)] {
        let r = Review::with_evidence(Some(retired));
        r.approve();
        assert!(r.progress(&r.plan).met());
        let elsewhere = EDITED_ELSEWHERE[0];
        grant(
            &r.home,
            ("elsewhere", r.owner.principal()),
            OWNER,
            worth_query_host::GrantTarget::Scope(elsewhere),
        );
        let other = edit(&r.owner, |d| d.insert(part()));
        if joins {
            edit(&r.owner, plant::found_first);
        } else {
            edit(&r.owner, |d| d.move_scope(other, elsewhere));
        }
        let r = r.reopen();
        let progress = r.progress(&r.plan);
        if retired {
            assert_eq!(progress.verdict, GateReadiness::Fail);
            assert_eq!(progress.reason, Some(ReadinessReason::AnswerNotCurrent));
            assert_eq!(
                r.land(Run::Fresh).unwrap_err().kind(),
                worth_query_host::RefusalKind::StalePlan
            );
        } else {
            assert!(progress.met());
            r.land(Run::Fresh).and_then(Acted::executed).unwrap();
        }
        assert_eq!(
            r.owner.pin().unwrap().row(r.row).unwrap().released,
            !retired
        );
    }
}

#[test]
fn a_case_automatically_fences_the_answer_inputs_changed_by_the_approved_action() {
    let r = Review::new(true);
    r.approve();
    let r = r.reopen();
    assert!(r.progress(&r.plan).met());
    let result = r.owner.act_approved(Run::Fresh, &r.plan, None, |d, _| {
        d.set(r.row, Part::ANALYSIS, 99)?;
        d.set(r.row, Part::RELEASED, true)
    });
    assert!(
        matches!(result, Err(Error::Relational(ref e)) if matches!(**e, worth_relational::Error::AskedThenChanged))
    );
    r.land(Run::Fresh).and_then(Acted::executed).unwrap();
}

#[test]
fn a_decoded_citation_cannot_reveal_an_answer_hidden_from_the_reviewer() {
    use worth_query_host::GrantTarget;
    let r = Review::new(true).reopen();
    let reviewer = super::super::fixture::entrant(&r.home, "limited");
    for (name, target) in [
        ("enter", GrantTarget::Branch(worth_query_host::MAIN)),
        ("subject", GrantTarget::Entity(r.row.id())),
    ] {
        grant(
            &r.home,
            (name, reviewer),
            &[Ability::Read, Ability::Approve],
            target,
        );
    }
    let reader = r.home.session(reviewer).unwrap();
    let visible = Release {
        limit: None,
        ..r.input
    };
    reader.preview_action(r.row.id(), visible).unwrap();
    assert!(matches!(
        reader.preview_action(r.row.id(), r.input),
        Err(Error::NotFound(_))
    ));
    assert!(reader.branches().approve(r.plan.proposal()).is_err());
    assert!(!r.progress(&r.plan).met());
}
