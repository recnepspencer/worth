use super::*;
use worth_query_host::{
    SignedMergePlan, SignedMergePreparation as Preparation, SignedMergeStatus as Status,
    StagedSignedMerge,
};
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionBranchesExt;

fn vector(source: &str, name: &str) -> Vec<i64> {
    source
        .lines()
        .find_map(|l| l.strip_prefix(&format!("def {name} : List Nat := [")))
        .unwrap()
        .trim_end_matches(']')
        .split(", ")
        .map(|n| n.parse().unwrap())
        .collect()
}
type Plan = SignedMergePlan<Program, Sign>;

impl Release {
    fn signed(&self, key: u8) -> Plan {
        self.signed_with(key, Vec::new()).unwrap()
    }
    fn signed_with(&self, key: u8, mut more: Vec<SignOp>) -> Result<Plan, Error> {
        let mut intent = self.intent.clone();
        intent.source_pinned = false;
        let refs = self
            .actor
            .branches()
            .governed(intent, None)
            .ref_transaction()
            .unwrap()
            .pin("release/revA", LandedCommit)
            .tag(7, None, LandedCommit)
            .protect(
                self.source,
                BranchProtection::open()
                    .forbid_delete()
                    .forbid_direct_writes()
                    .forbid_merge_into(),
            );
        let review = refs.review(self.source).unwrap();
        let mut extra = vec![SignOp::CheckAmount {
            row: self.rows[0],
            expected: 1,
        }];
        extra.append(&mut more);
        review.with_ticket([key; 32]).land_with(Sign {
            anchor: self.rows[2],
            value: 3,
            extra: worth_query_decl::BoundedVec::new(extra).unwrap(),
            pause: false,
        })
    }
    fn sign_proof(&self, p: &Plan) -> FreshAuthProof {
        issuer()
            .issue(
                &31,
                self.actor.principal(),
                p.proposal().intent(),
                [
                    GrantTarget::Branch(MAIN),
                    GrantTarget::Entity(self.rows[2].id()),
                ],
            )
            .unwrap()
    }
    fn stage(&self, p: &Plan) -> StagedSignedMerge<Program> {
        let prepared = self
            .actor
            .prepare_signed_merge(p, Some(&self.sign_proof(p)), |v| {
                Ok(self.rows.map(|row| v.row(row).unwrap().amount))
            })
            .unwrap();
        let Preparation::Staged(stage, values) = prepared else {
            panic!("stage refused")
        };
        let rows = vector(
            include_str!("../../../../../proofs/lean/merge_candidate/MergeCandidate.lean"),
            "signedRows",
        );
        assert_eq!(values.as_slice(), rows);
        stage
    }
    fn voted(&self) -> Plan {
        let p = self.signed(1);
        for s in [&self.reviewer, &self.second] {
            s.branches().approve(p.proposal()).unwrap();
        }
        p
    }
    fn status(&self, p: &Plan) -> Status {
        self.actor
            .signed_merge_status(p.ticket(), p.digest())
            .unwrap()
    }
}

#[test]
fn two_teams_release_once() {
    let r = Release::new();
    let p = r.signed(1);
    assert!(matches!(r.status(&p), Status::Unused));
    let (ready, amount) = r
        .reviewer
        .inspect_signed_merge(&p, |input, view| {
            assert_eq!(input.value, 3);
            Ok(view.row(r.rows[2])?.amount)
        })
        .unwrap();
    assert_eq!(amount, 3);
    assert_eq!(ready.details().approvals.len(), 3);
    r.reviewer.branches().approve(p.proposal()).unwrap();
    let vectors = vector(
        include_str!("../../../../../proofs/lean/HostSoundness/Governance.lean"),
        "signedVectors",
    );
    let ready = r
        .actor
        .prepare_signed_merge(&p, Some(&r.sign_proof(&p)), |_| Ok(()));
    assert_eq!(
        i64::from(matches!(ready, Ok(Preparation::Staged(..)))),
        vectors[0]
    );
    drop(ready);
    r.second.branches().approve(p.proposal()).unwrap();
    assert!(r.actor.prepare_signed_merge(&p, None, |_| Ok(())).is_err());
    let stage = r.stage(&p);
    assert_eq!(
        i64::from(matches!(r.status(&p), Status::InFlight)),
        vectors[1]
    );
    assert!(matches!(
        r.actor.prepare_signed_merge(&p, None, |_| Ok(())),
        Ok(Preparation::Answered(Status::InFlight))
    ));
    drop(stage);
    assert!(matches!(r.status(&p), Status::Unused));
    let status = r.actor.publish_signed_merge(r.stage(&p)).unwrap();
    let Status::Published(receipt) = status else {
        panic!("{status:?}")
    };
    assert!(
        matches!(r.actor.prepare_signed_merge(&p,None,|_|Err::<(),_>(Error::release_unavailable())),Ok(Preparation::Answered(Status::Published(replay))) if replay==receipt)
    );
    let info = r
        .actor
        .history()
        .commit_info(receipt.commit)
        .unwrap()
        .unwrap();
    assert_eq!(info.signed_merge_digest(), Some(p.digest()));
    assert_eq!(info.parents().len(), 2);
    assert_eq!(info.approvers().len(), 2);
    let (who, ticket, digest) = (r.actor.principal(), p.ticket(), p.digest());
    drop(p);
    let Release {
        disk, source, rows, ..
    } = r;
    drop((r.home, r.actor, r.writers, r.reviewer, r.second));
    let home = open(&disk, clock());
    let s = home.session(who).unwrap();
    assert!(
        matches!(s.signed_merge_status(ticket,digest).unwrap(),Status::Published(old) if old==receipt)
    );
    let b = s.branches();
    assert_eq!(b.tag(MAIN, 7).unwrap(), Some(receipt.commit));
    assert!(b.protection(source).unwrap().forbids_delete());
    b.switch(b.lookup("release/revA").unwrap()).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), receipt.commit);
    assert_eq!(rows.map(|row| pin.row(row).unwrap().amount), [1, 1, 3]);
}

#[test]
fn stale_source_publishes_nothing() {
    let r = Release::new();
    let p = r.voted();
    let stage = r.stage(&p);
    change(&r.writers[0], r.rows[0], 2);
    assert!(r.actor.publish_signed_merge(stage).is_err());
    assert!(matches!(r.status(&p), Status::Unused));
    assert_eq!(r.actor.branches().tag(MAIN, 7).unwrap(), None);
    assert_eq!(r.actor.pin().unwrap().row(r.rows[2]).unwrap().amount, 0);
}

#[test]
fn exact_inputs_prevent_vote_or_challenge_substitution() {
    let r = Release::new();
    let p = r.voted();
    let same = r.signed(1);
    let other = r.signed(2);
    assert_eq!(p.digest(), same.digest());
    assert_ne!(p.digest(), other.digest());
    assert!(r
        .actor
        .prepare_signed_merge(&other, Some(&r.sign_proof(&other)), |_| Ok(()))
        .is_err());
    assert!(r
        .actor
        .prepare_signed_merge(&p, Some(&r.sign_proof(&other)), |_| Ok(()))
        .is_err());
    let branch_only = r.proof(r.actor.principal(), p.proposal().intent());
    assert!(r
        .actor
        .prepare_signed_merge(&p, Some(&branch_only), |_| Ok(()))
        .is_err());
    let foreign = Release::new();
    assert!(foreign
        .actor
        .inspect_signed_merge(&p, |_, _| Ok(()))
        .is_err());
    assert!(r
        .second
        .prepare_signed_merge(&p, Some(&r.sign_proof(&p)), |_| Ok(()))
        .is_err());
    assert!(foreign.actor.publish_signed_merge(r.stage(&p)).is_err());
    assert!(r.second.publish_signed_merge(r.stage(&p)).is_err());
    assert!(matches!(r.status(&p), Status::Unused));
    assert!(matches!(
        r.actor.publish_signed_merge(r.stage(&p)),
        Ok(Status::Published(_))
    ));
    assert!(matches!(r.status(&other), Status::Unused));
    assert!(matches!(
        r.actor.signed_merge_status(p.ticket(), other.digest()),
        Ok(Status::Conflict)
    ));
}

#[test]
fn changed_scope_or_expired_proof_refuses_every_component() {
    for injection in 0..3 {
        let r = Release::new();
        let p = r.voted();
        let stage = r.stage(&p);
        match injection {
            0 => r.time.advance(Duration::from_micros(21)).map(drop).unwrap(),
            1 => {
                r.home
                    .govern(|tx| {
                        tx.revoke(
                            GrantTarget::Branch(MAIN),
                            worth_query_host::grant_named(b"reviewer@main"),
                        )
                    })
                    .unwrap();
            }
            _ => {
                r.advance(2);
            }
        }
        let before = r.actor.pin().unwrap().commit();
        assert!(
            r.actor.publish_signed_merge(stage).is_err(),
            "injection {injection}"
        );
        assert_eq!(r.actor.pin().unwrap().commit(), before);
        assert!(matches!(r.status(&p), Status::Unused));
        assert_eq!(r.actor.branches().tag(MAIN, 7).unwrap(), None);
        assert!(r.actor.branches().lookup("release/revA").is_err());
        assert!(!r
            .actor
            .branches()
            .protection(r.source)
            .unwrap()
            .forbids_delete());
    }
}

#[test]
fn external_twins_withhold_empty_busy_and_installed_keys() {
    let r = Release::new();
    let reader = r
        .home
        .session(principal(
            &r.home,
            "limited",
            &[Ability::Read, Ability::Write],
        ))
        .unwrap();
    let p = r.voted();
    let status = || reader.signed_merge_status(p.ticket(), p.digest()).unwrap();
    assert!(matches!(status(), Status::Withheld));
    assert!(reader.inspect_signed_merge(&p, |_, _| Ok(())).is_err());
    let stage = r.stage(&p);
    assert!(matches!(status(), Status::Withheld));
    assert!(matches!(
        r.actor.publish_signed_merge(stage),
        Ok(Status::Published(_))
    ));
    assert!(matches!(status(), Status::Withheld));
    assert!(matches!(r.status(&p), Status::Published(_)));
}

#[test]
fn lost_reply_survives_newer_history_and_checkpoint() {
    let r = Release::new();
    let p = r.voted();
    let Status::Published(original) = r.actor.publish_signed_merge(r.stage(&p)).unwrap() else {
        panic!("no receipt")
    };
    let mut expected = original.commit;
    for (name, amount) in [("later", 7), ("latest", 9)] {
        let b = r.actor.branches();
        let branch = b.create(name).unwrap();
        b.switch(branch).unwrap();
        change(&r.actor, r.rows[2], amount);
        b.switch(MAIN).unwrap();
        let refs = b
            .ref_transaction()
            .unwrap()
            .tag(7, Some(expected), LandedCommit);
        let review = refs.review(branch).unwrap();
        r.reviewer
            .branches()
            .approve(review.proposal().unwrap())
            .unwrap();
        expected = refs
            .merge(branch, Some(review.digest().unwrap()), None)
            .unwrap()
            .commit()
            .unwrap();
        assert_eq!(b.tag(MAIN, 7).unwrap(), Some(expected));
    }
    worth_query_ops::OpsHome::new(&r.home)
        .retire_keyed_runs(Duration::ZERO)
        .unwrap();
    assert_ne!(r.actor.pin().unwrap().commit(), original.commit);
    assert!(matches!(r.status(&p), Status::Published(found) if found==original));
    worth_query_ops::OpsHome::new(&r.home).checkpoint().unwrap();
    let who = r.actor.principal();
    let key = p.ticket();
    drop((r.home, r.actor, r.writers, r.reviewer, r.second, p));
    r.disk.crash();
    let home = open(&r.disk, clock());
    let s = home.session(who).unwrap();
    assert!(
        matches!(s.signed_merge_status(key,original.digest), Ok(Status::Published(found)) if found==original)
    );
}

mod sequence;
mod source_rows;
mod team_votes;

#[test]
fn contained_source_is_refused_before_running_the_action() {
    let r = Release::new();
    let source = r.actor.branches().create("unchanged").unwrap();
    let refs = r
        .actor
        .branches()
        .ref_transaction()
        .unwrap()
        .tag(7, None, LandedCommit);
    let review = refs.review(source).unwrap();
    r.hooks.panic_if_sign_runs.store(true, Ordering::SeqCst);
    let result = review
        .with_ticket([1; 32])
        .land_with(Sign::simple(r.rows[2], 3));
    assert!(matches!(result, Err(ref e) if e.code() == "HOST_NO_MERGE_CONTRIBUTION"));
    assert_eq!(r.actor.branches().tag(MAIN, 7).unwrap(), None);
}

#[test]
fn stale_review_and_pinned_source_intent_cannot_start_a_draft() {
    for pinned in [true, false] {
        let r = Release::new();
        let mut intent = r.intent.clone();
        intent.source_pinned = pinned;
        let refs = r
            .actor
            .branches()
            .governed(intent, None)
            .ref_transaction()
            .unwrap()
            .tag(7, None, LandedCommit);
        let review = refs.review(r.source).unwrap();
        if !pinned {
            change(&r.writers[0], r.rows[0], 42);
        }
        r.hooks.panic_if_sign_runs.store(true, Ordering::SeqCst);
        let result = review
            .with_ticket([1; 32])
            .land_with(Sign::simple(r.rows[2], 3));
        assert!(result.is_err());
        assert_eq!(r.actor.branches().tag(MAIN, 7).unwrap(), None);
    }
}

#[test]
fn only_the_resolved_and_voted_action_can_land_with_the_merge() {
    use worth_query_host::{ReviewTarget, Side};
    let r = Release::new();
    let [a, b, anchor] = r.rows;
    seeded(&r.home, || {
        change(&r.actor, a, 8);
        change(&r.actor, b, 9);
    });
    let before = r.actor.pin().unwrap();
    let source = r.writers[0].pin().unwrap().commit();
    let mut intent = r.intent.clone();
    intent.source_pinned = false;
    let mut review = r
        .actor
        .branches()
        .governed(intent, None)
        .review(ReviewTarget::Merge(r.source))
        .unwrap();
    assert_eq!(review.conflicts().len(), 2);
    let question = |row: EntityRef<Entry>| {
        review
            .conflicts()
            .iter()
            .find(|c| c.entity() == row.id())
            .unwrap()
            .clone()
    };
    let (first, last) = (question(a), question(b));
    review.resolve(&first, Side::Source).unwrap();
    assert_eq!(review.unresolved().unwrap(), [&last]);
    r.hooks.panic_if_sign_runs.store(true, Ordering::SeqCst);
    let error = review.land_with(Sign::simple(anchor, 3)).err().unwrap();
    assert_eq!(error.code(), "HOST_UNRESOLVED_CONFLICTS");
    assert!(error.to_string().contains(&format!("{last:?}")));
    assert!(!error.to_string().contains(&format!("{first:?}")));
    r.hooks.panic_if_sign_runs.store(false, Ordering::SeqCst);
    review.resolve(&last, Side::Target).unwrap();
    let plan = review.land_with(Sign::simple(anchor, 3)).unwrap();
    let (_, inspected) = r
        .reviewer
        .inspect_signed_merge(&plan, |_, world| {
            Ok(r.rows.map(|row| world.row(row).unwrap().amount))
        })
        .unwrap();
    assert_eq!(inspected, [1, 9, 3]);
    for voter in [&r.reviewer, &r.second] {
        let vote = voter.branches().approve(plan.proposal()).unwrap();
        assert_eq!(vote.digest(), plan.digest());
    }
    assert_eq!(before.commit(), r.actor.pin().unwrap().commit());
    let Preparation::Staged(stage, prepared) = r
        .actor
        .prepare_signed_merge(&plan, Some(&r.sign_proof(&plan)), |world| {
            Ok(r.rows.map(|row| world.row(row).unwrap().amount))
        })
        .unwrap()
    else {
        panic!("missing settlement")
    };
    assert_eq!(prepared, inspected);
    let Status::Published(receipt) = r.actor.publish_signed_merge(stage).unwrap() else {
        panic!("missing receipt")
    };
    let info = r
        .actor
        .history()
        .commit_info(receipt.commit)
        .unwrap()
        .unwrap();
    assert_eq!(info.parents(), [before.commit(), source]);
    assert_eq!(info.signed_merge_digest(), Some(plan.digest()));
    let after = r.actor.pin().unwrap();
    assert_eq!(after.commit(), receipt.commit);
    assert_eq!(r.rows.map(|row| after.row(row).unwrap().amount), inspected);
}

#[test]
fn identity_cases_match_the_reviewed_action_and_both_head_fences() {
    let cases = vector(
        include_str!("../../../../../proofs/lean/merge_candidate/MergeCandidate.lean"),
        "identityCases",
    );
    let actual = [0, 1, 2, 3].map(|case| {
        let r = Release::new();
        let voted = r.voted();
        let candidate = if case == 1 {
            // Different payload and identical final rows, edits and ticket.
            let other = r
                .signed_with(
                    1,
                    vec![SignOp::CheckAmount {
                        row: r.rows[1],
                        expected: 1,
                    }],
                )
                .unwrap();
            assert_ne!(voted.digest(), other.digest());
            other
        } else {
            voted
        };
        if case == 2 {
            r.advance(2);
        }
        if case == 3 {
            change(&r.writers[0], r.rows[0], 2);
        }
        let result =
            r.actor
                .prepare_signed_merge(&candidate, Some(&r.sign_proof(&candidate)), |_| Ok(()));
        let published = match result {
            Ok(Preparation::Staged(stage, ())) => matches!(
                r.actor.publish_signed_merge(stage),
                Ok(Status::Published(_))
            ),
            Ok(Preparation::Answered(_)) | Err(_) => false,
        };
        assert_eq!(
            matches!(r.status(&candidate), Status::Published(_)),
            published
        );
        i64::from(published)
    });
    assert_eq!(actual.as_slice(), cases);
}
