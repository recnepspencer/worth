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
        let other = edit(&r.owner, vec![PlantOp::InsertPart { until_micros: None }]).parts[0];
        if joins {
            edit(&r.owner, vec![PlantOp::FoundFirst]);
        } else {
            edit(
                &r.owner,
                vec![PlantOp::MovePartScope {
                    row: other,
                    scope: elsewhere.get(),
                }],
            );
        }
        let r = r.reopen();
        let progress = r.progress(&r.plan);
        if retired {
            assert_eq!(progress.verdict, GateReadiness::Fail);
            assert_eq!(progress.reason, Some(ReadinessReason::AnswerNotCurrent));
            assert_eq!(
                r.land(None).unwrap_err().kind(),
                worth_query_host::RefusalKind::StalePlan
            );
        } else {
            assert!(progress.met());
            r.land(None).and_then(Acted::executed).unwrap();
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
    *r.hooks.set_analysis_on_release.lock().unwrap() = Some(99);
    let result = r.owner.act(Run::approved(&r.plan));
    *r.hooks.set_analysis_on_release.lock().unwrap() = None;
    assert!(matches!(result, Err(ref __e) if __e.code() == "REL_ASKED_THEN_CHANGED"));
    r.land(None).and_then(Acted::executed).unwrap();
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
        ..r.input.clone()
    };
    reader.review_action(visible).unwrap();
    assert!(matches!(
        reader.review_action(r.input.clone()),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
    assert!(reader.branches().approve(r.plan.proposal()).is_err());
    assert!(!r.progress(&r.plan).met());
}
