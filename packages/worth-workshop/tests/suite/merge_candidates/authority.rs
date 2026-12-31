use super::*;
use worth_query_host::{Resolution, ReviewTarget};
fn stale<T>(answer: Result<T, Error>) {
    assert!(matches!(answer, Err(ref e) if e.kind() == RefusalKind::Stale));
}

#[test]
fn only_the_issuing_review_actor_and_exact_heads_can_use_choices() -> Test {
    let (home, _) = open(&RamDisk::new())?;
    let actor = buyer(&home, "buyer")?;
    let peer = buyer(&home, "peer")?;
    draft(&actor)?;
    let b = actor.branches();
    let source = b.create("supplier")?;
    quantity(&actor, source, 1, 7)?;
    quantity(&actor, MAIN, 1, 4)?;
    let review = b.review(ReviewTarget::Merge(source))?;
    let mut res = review.clone_merge()?;
    let [field] = review.conflicts() else {
        return Err("one conflict".into());
    };
    res.resolve(field, Side::Source)?;
    let mut refreshed = res.clone_merge()?;
    refreshed.refresh()?;
    let digest = refreshed.digest()?;
    let mut other = b.review(ReviewTarget::Merge(source))?;
    stale(other.resolve(field, Side::Target));
    let foreign = peer.branches();
    stale(foreign.save_merge_review_choices(&res));
    stale(foreign.ref_transaction()?.land(res.clone_merge()?, None));
    let tagged = b
        .ref_transaction()?
        .tag(1, None, worth_query_decl::RefOrigin::LandedCommit);
    stale(tagged.land(res.clone_merge()?, None));
    let saved = b.save_merge_review_choices(&res)?;
    stale(saved.chosen(field));
    let resumed = b.resume_merge_review(source)?.ok_or("missing draft")?;
    for current in [&saved, &resumed] {
        let [question] = current.conflicts() else {
            return Err("one saved question".into());
        };
        assert_eq!(
            current.chosen(question)?,
            Some(Resolution::Side(Side::Source))
        );
        assert_eq!(current.digest()?, digest);
    }
    assert!(foreign.resume_merge_review(source)?.is_none());
    let changed = actor.branches().governed(
        worth_query_host::BranchIntent {
            payload: Some(worth_query_host::IntentDigest::new([9; 32])),
            ..Default::default()
        },
        None,
    );
    stale(changed.resume_merge_review(source));
    quantity(&actor, MAIN, 2, 5)?;
    stale(res.with_candidate(|_| Ok(())));
    stale(b.save_merge_review_choices(&res));
    stale(b.resume_merge_review(source));
    stale(b.ref_transaction()?.land(res.clone_merge()?, None));
    Ok(())
}

#[test]
fn revocation_during_inspection_withholds_the_answer() -> Test {
    let (home, _) = open(&RamDisk::new())?;
    let actor = buyer(&home, "buyer")?;
    draft(&actor)?;
    let source = actor.branches().create("supplier")?;
    quantity(&actor, source, 1, 7)?;
    let review = actor.branches().review(ReviewTarget::Merge(source))?;
    let result = review.with_candidate(|p| {
        let line = p.row(line_ref(1, 1))?;
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"withdraw"),
                actor.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(line_scope()),
            ))
        })?;
        Ok(line.quantity)
    });
    assert!(matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    Ok(())
}

#[test]
fn price_review_with_moving_target() -> Test {
    use worth_query_host::LandingOutcome;
    for reverse in [false, true] {
        let (home, _) = open(&RamDisk::new())?;
        let reviewer = buyer(&home, "buyer")?;
        draft(&reviewer)?;
        let branches = reviewer.branches();
        let fork = branches.create("proposal")?;
        let (target, proposal) = if reverse { (fork, MAIN) } else { (MAIN, fork) };
        let line = line_ref(1, 1);
        let price = |branch, cents| -> Test {
            branches.switch(branch)?;
            reviewer
                .act(Run::fresh(line, DraftOrder {}), |d, _| {
                    d.set(line, PoLine::UNIT_PRICE_CENTS, cents)?;
                    d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, cents)
                })
                .and_then(Acted::executed)?;
            Ok(())
        };
        price(proposal, 12)?;
        price(target, 14)?;
        let mut review = branches.review(ReviewTarget::Merge(proposal))?;
        let conflicts = review.conflicts().to_vec();
        assert_eq!(conflicts.len(), 2);
        for conflict in conflicts {
            review.resolve(&conflict, Side::Target)?;
        }
        assert_eq!(
            review.with_candidate(|p| Ok(p.row(line)?.unit_price_cents))?,
            14
        );
        price(target, 15)?;
        let moved = reviewer.pin()?.commit();
        let LandingOutcome::NotReady {
            review: mut next,
            reopened,
        } = review.commit(None, None)?
        else {
            return Err("a stale review moved the target".into());
        };
        assert_eq!(reviewer.pin()?.commit(), moved);
        assert_eq!(reopened.len(), 2);
        for conflict in reopened {
            assert_eq!(next.chosen(&conflict)?, None);
            next.resolve(&conflict, Side::Source)?;
        }
        assert!(matches!(
            next.commit(None, None)?,
            LandingOutcome::Landed { .. }
        ));
        let row = reviewer.pin()?.row(line)?;
        assert_eq!((row.unit_price_cents, row.line_total_cents), (12, 12));
    }
    Ok(())
}
