use super::*;
use crate::suite::fixture::{grant, VIEWER};
use worth_query_host::{Ability, GrantTarget, ScopeKey};

#[test]
fn deletion_removes_a_surcharge_the_other_branch_still_uses() {
    let (_home, s, _) = setup();
    let (order, [a, b]) = seed(&s, 1);
    let source = s.branches().create("remove").unwrap();
    revise(&s, order, a, Some(9), 11);
    s.branches().switch(source).unwrap();
    revise(&s, order, b, None, 1);
    s.branches().switch(MAIN).unwrap();
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(source, &choices).unwrap();
    let candidate = review.candidate(&s).unwrap().unwrap();
    check(&candidate, order, 9);
    s.branches()
        .merge_branch(source, &choices, Some(review.digest()), None)
        .unwrap();
    check(&s.pin().unwrap(), order, 9);
}

#[test]
fn refused_or_different_settlement_never_publishes() {
    let (_home, s, state) = setup();
    let (order, source, _) = diverge(&s, false);
    let before = s.pin().unwrap().commit();
    let choices = Resolutions::new();
    let digest = s
        .branches()
        .preview_merge(source, &choices)
        .unwrap()
        .digest();
    state.lock().unwrap().offset = 1;
    assert_ne!(
        s.branches()
            .preview_merge(source, &choices)
            .unwrap()
            .digest(),
        digest
    );
    let land = || {
        s.branches()
            .merge_branch(source, &choices, Some(digest), None)
            .unwrap_err()
    };
    assert_eq!(land().spec().code, "REL_MERGE_PLAN_CHANGED");
    state.lock().unwrap().refuse = true;
    let preview = s.branches().preview_merge(source, &choices).unwrap_err();
    assert_eq!(preview.spec().code, "REL_RECOMPUTE_REFUSED");
    assert_eq!(land().to_string(), preview.to_string());
    assert!(!preview.to_string().contains(&format!("{:?}", order.id())));
    assert_eq!(s.pin().unwrap().commit(), before);
    check(&s.pin().unwrap(), order, 7);
}

#[test]
fn either_moved_head_invalidates_candidate_and_landing() {
    for move_source in [true, false] {
        let (_home, s, _) = setup();
        let (_, source, _) = diverge(&s, false);
        let choices = Resolutions::new();
        let review = s.branches().preview_merge(source, &choices).unwrap();
        if move_source {
            s.branches().switch(source).unwrap();
        }
        seed(&s, 3);
        s.branches().switch(MAIN).unwrap();
        let head = s.pin().unwrap().commit();
        assert!(review.candidate(&s).is_err());
        let refusal = s
            .branches()
            .merge_branch(source, &choices, Some(review.digest()), None)
            .unwrap_err();
        assert_eq!(refusal.spec().code, "REL_MERGE_PLAN_CHANGED");
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn a_fast_forward_selects_the_source_without_invoking_the_step() {
    let (_home, s, state) = setup();
    let (order, [a, _]) = seed(&s, 1);
    let source = s.branches().create("forward").unwrap();
    s.branches().switch(source).unwrap();
    revise(&s, order, a, Some(10), 12);
    let tip = s.pin().unwrap().commit();
    s.branches().switch(MAIN).unwrap();
    state.lock().unwrap().refuse = true;
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(source, &choices).unwrap();
    assert!(review.fast_forward());
    check(&review.candidate(&s).unwrap().unwrap(), order, 12);
    s.branches()
        .merge_branch(source, &choices, Some(review.digest()), None)
        .unwrap();
    assert_eq!(s.pin().unwrap().commit(), tip);
    assert!(state.lock().unwrap().calls.is_empty());
}

#[test]
fn criss_cross_bases_still_schedule_one_subject() {
    let (_home, s, state) = setup();
    let (order, source, [a, b]) = diverge(&s, false);
    let original = s.branches().create("first").unwrap();
    let choices = Resolutions::new();
    let land = |branch| {
        let review = s.branches().preview_merge(branch, &choices).unwrap();
        s.branches()
            .merge_branch(branch, &choices, Some(review.digest()), None)
            .unwrap();
    };
    land(source);
    s.branches().switch(source).unwrap();
    land(original);
    revise(&s, order, b, Some(7), 12);
    s.branches().switch(MAIN).unwrap();
    revise(&s, order, a, Some(6), 12);
    assert_eq!(s.branches().divergence(source).unwrap().bases.len(), 2);
    state.lock().unwrap().calls.clear();
    // Each input was changed on just one of the two bases. Keep the
    // newer edit on each side. A graph or name conflict cannot pass.
    let review = s.branches().preview_merge(source, &choices).unwrap();
    assert_eq!(review.conflicts().len(), 2);
    let mut resolved = Resolutions::new();
    for conflict in review.conflicts() {
        assert!([a.id(), b.id()].contains(&conflict.entity()));
        resolved.choose(
            conflict,
            if conflict.entity() == a.id() {
                Side::Target
            } else {
                Side::Source
            },
        );
    }
    let ready = s.branches().preview_merge(source, &resolved).unwrap();
    assert!(ready.conflicts().is_empty());
    s.branches()
        .merge_branch(source, &resolved, Some(ready.digest()), None)
        .unwrap();
    check(&s.pin().unwrap(), order, 13);
    assert_eq!(state.lock().unwrap().calls, [order, order]);
}

#[test]
fn hidden_changes_do_not_run_the_step_or_change_the_disclosed_review() {
    let world = |hidden: bool| {
        let (home, s, state) = setup();
        let other = ScopeKey::new(123);
        grant(
            &home,
            ("other", s.principal()),
            OWNER,
            GrantTarget::Scope(other),
        );
        let reader = principal(&home, "review", VIEWER);
        grant(
            &home,
            ("can-review", reader),
            &[Ability::Merge],
            GrantTarget::Branch(MAIN),
        );
        let reader = home.session(reader).unwrap();
        let (order, source, _) = diverge(&s, false);
        if hidden {
            s.branches().switch(source).unwrap();
            edit(&s, |w| w.in_scope(other).insert(Order { number: 8 }));
            s.branches().switch(MAIN).unwrap();
        }
        let choices = Resolutions::new();
        let preview = || reader.branches().preview_merge(source, &choices);
        let review = preview().unwrap();
        assert!(review.candidate(&s).is_err());
        let candidate = review.candidate(&reader).unwrap().unwrap();
        assert!(candidate.partition::<Order>(other).unwrap().is_empty());
        let names = check(&candidate, order, 11);
        assert_eq!(state.lock().unwrap().calls, [order]);
        state.lock().unwrap().refuse = true;
        (
            review.conflicts().len(),
            names,
            review.landed().unwrap().to_vec(),
            review.landed_values().unwrap().to_vec(),
            review.landed_edges().unwrap().to_vec(),
            format!("{:?}", review.readiness()),
            format!("{:?}", preview().unwrap_err()),
        )
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn a_declared_family_cannot_open_without_its_step() {
    assert!(Home::<Sales>::open(RamMedia::new(&RamDisk::new()), config()).is_err());
}

#[test]
fn the_final_graph_has_to_pass_the_normal_invariant() {
    let (_home, s, _) = setup();
    let (order, [a, b]) = seed(&s, 1);
    let source = s.branches().create("increase").unwrap();
    revise(&s, order, a, Some(11), 13);
    s.branches().switch(source).unwrap();
    revise(&s, order, b, Some(12), 13);
    s.branches().switch(MAIN).unwrap();
    let head = s.pin().unwrap().commit();
    let choices = Resolutions::new();
    assert!(matches!(
        s.branches().preview_merge(source, &choices),
        Err(Error::Invariant {
            rule: "sale.limit",
            ..
        })
    ));
    assert!(s
        .branches()
        .merge_branch(source, &choices, None, None)
        .is_err());
    assert_eq!(head, s.pin().unwrap().commit());
    check(&s.pin().unwrap(), order, 13);
}

#[test]
fn saved_choices_and_a_read_only_approval_bind_the_same_graph() {
    let (home, s, _) = setup();
    let approver = principal(&home, "reviewer", VIEWER);
    grant(
        &home,
        ("approve", approver),
        &[Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    let reviewer = home.session(approver).unwrap();
    let (order, source, _) = diverge(&s, true);
    let mut choices = Resolutions::new();
    let review = reviewer.branches().preview_merge(source, &choices).unwrap();
    choices.choose(&review.conflicts()[0], Side::Source);
    let ready = reviewer.branches().preview_merge(source, &choices).unwrap();
    let names = check(&ready.candidate(&reviewer).unwrap().unwrap(), order, 11);
    let digest = ready.digest();
    reviewer
        .branches()
        .save_merge_review_choices(source, &choices, digest)
        .unwrap();
    assert_eq!(
        reviewer.branches().resume_merge_review(source).unwrap(),
        Some((choices.clone(), digest))
    );
    let approval = reviewer
        .branches()
        .approve_plan((MAIN, source), &choices, digest)
        .unwrap();
    s.branches()
        .merge_branch(source, &choices, Some(digest), Some(&approval))
        .unwrap();
    assert_eq!(names, check(&s.pin().unwrap(), order, 11));
}

#[test]
fn a_step_can_read_beyond_the_first_page_of_merged_inputs() {
    let (_home, s, _) = setup();
    let (order, [a, b]) = seed(&s, 1);
    edit(&s, |w| {
        for _ in 0..100 {
            w.insert(Line { order, amount: -1 })?;
        }
        graph(w, order, -97)
    });
    let source = s.branches().create("large").unwrap();
    revise(&s, order, a, Some(-2), -100);
    s.branches().switch(source).unwrap();
    revise(&s, order, b, Some(-3), -102);
    s.branches().switch(MAIN).unwrap();
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(source, &choices).unwrap();
    let before = review.candidate(&s).unwrap().unwrap();
    s.branches()
        .merge_branch(source, &choices, Some(review.digest()), None)
        .unwrap();
    let after = s.pin().unwrap();
    let rows = after.query(Totals { order }).unwrap();
    assert_eq!(rows.rows().len(), 1);
    assert_eq!(
        after.row(rows.rows()[0].id().unwrap()).unwrap().amount,
        -105
    );
    assert!(before.get(order).is_err());
}
