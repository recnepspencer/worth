//! The approval account survives crash recovery. A later attempt evaluates
//! the case on its own branch root and must still justify every answer.
mod plant;
use super::fixture::{clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER};
use plant::{ask, edit, open, part, part_until, Part, Plan, Plant, Release, Row, User};
use std::{sync::Arc, time::Duration};
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{
    Acted, ApprovalDiscard, ApprovalOutcome, ApprovalProgress, Error, GateReadiness, Home,
    ManualClock, RamDisk, RamMedia, ReadinessReason, Run, RunKey,
};

struct Review {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    home: Home<Plant>,
    owner: User,
    voters: [User; 2],
    row: Row,
    plan: Plan,
    input: Release,
}

impl Review {
    fn new(with_answers: bool) -> Self {
        Self::with_evidence(with_answers.then_some(false))
    }

    fn with_evidence(links: Option<bool>) -> Self {
        let disk = RamDisk::new();
        let clock = clock();
        let home = open(&disk, clock.clone());
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let voters = ["qa", "safety"].map(|name| {
            home.session(principal(&home, name, &[Ability::Read, Ability::Approve]))
                .unwrap()
        });
        let row = edit(&owner, |draft| draft.insert(part()));
        let mut input = Release {
            lot: 8,
            ..Default::default()
        };
        if let Some(links) = links {
            let other = edit(&owner, |draft| {
                draft.insert(part_until(Some(Timestamp::from_unix_micros(1_000_005))))
            });
            let limit = ask(&owner, other);
            input.limit = Some(
                worth_query_decl::FieldType::from_value(&worth_value::Value::Entity(limit.id()))
                    .unwrap(),
            );
            if links {
                input.links = Some(plant::ask_links(&owner, row));
            } else {
                input.analysis = Some(ask(&owner, row));
            }
        }
        let plan = owner.preview_action(row.id(), input).unwrap();
        Self {
            disk,
            clock,
            home,
            owner,
            voters,
            row,
            plan,
            input,
        }
    }

    fn approve(&self) {
        for voter in &self.voters {
            assert_eq!(
                voter
                    .branches()
                    .approve(self.plan.proposal())
                    .unwrap()
                    .outcome(),
                ApprovalOutcome::Counted
            );
        }
    }
    fn preview(&self) -> Plan {
        self.owner
            .preview_action(self.row.id(), self.input)
            .unwrap()
    }
    fn progress(&self, plan: &Plan) -> ApprovalProgress {
        self.owner
            .approval_readiness(plan.proposal())
            .unwrap()
            .approvals
            .remove(0)
            .1
    }
    fn land(&self, run: Run) -> Result<Acted<()>, Error> {
        self.owner.act_approved(run, &self.plan, None, |draft, _| {
            draft.set(self.row, Part::RELEASED, true)
        })
    }
    fn reopen(self) -> Self {
        let owner = self.owner.principal();
        let voters = self.voters.each_ref().map(User::principal);
        drop((self.owner, self.voters));
        self.home.checkpoint().unwrap();
        drop(self.home);
        self.disk.crash();
        let home = open(&self.disk, self.clock.clone());
        Self {
            owner: home.session(owner).unwrap(),
            voters: voters.map(|id| home.session(id).unwrap()),
            home,
            ..self
        }
    }
}

#[test]
fn votes_survive_a_thousand_edits_and_equal_output_after_reopen() {
    let r = Review::new(false);
    r.approve();
    let other = edit(&r.owner, |d| d.insert(part()));
    for color in 1..=1_000 {
        edit(&r.owner, |d| d.set(other, Part::COLOR, color));
        assert_eq!(r.preview().digest(), r.plan.digest());
    }
    edit(&r.owner, |d| {
        d.set(r.row, Part::COLOR, 99)?;
        d.set(r.row, Part::MARGIN, 2)
    });
    let r = r.reopen();
    let fresh = r.preview();
    assert_eq!(fresh.digest(), r.plan.digest());
    let ready = r.progress(&fresh);
    assert!(ready.met());
    assert_eq!(ready.approvers.len(), 2);
    assert!(ready.discarded.is_empty());
    r.land(Run::Fresh).and_then(Acted::executed).unwrap();
    assert!(r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn supersession_names_only_a_disclosed_changed_output() {
    for hidden in [false, true] {
        let r = Review::new(false);
        r.approve();
        edit(&r.owner, |d| {
            if hidden {
                d.set(r.row, Part::PRIVATE, 2)
            } else {
                d.set(r.row, Part::DIAMETER, 11)
            }
        });
        let r = r.reopen();
        let current = r.preview();
        assert_ne!(current.digest(), r.plan.digest());
        for plan in [&current, &r.plan] {
            let ready = r.progress(plan);
            assert_eq!(
                ready.verdict,
                if hidden {
                    GateReadiness::Unknown
                } else {
                    GateReadiness::Fail
                }
            );
            assert_eq!(
                ready.reason,
                Some(if hidden {
                    ReadinessReason::CaseUnavailable
                } else {
                    ReadinessReason::CaseChanged("diameter")
                })
            );
            assert!(ready.approvers.is_empty());
            assert_eq!(ready.discarded.len(), 2);
            assert!(ready
                .discarded
                .iter()
                .all(|(_, why)| *why == ApprovalDiscard::PlanChanged));
        }
        assert!(r.voters[0].branches().approve(r.plan.proposal()).is_err());
        for voter in &r.voters {
            voter.branches().approve(current.proposal()).unwrap();
        }
        assert!(r.progress(&current).met());
        assert!(!r.progress(&r.plan).met());
        assert!(r.land(Run::Fresh).is_err());
        assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
    }
}

#[test]
fn an_edit_during_execution_cannot_rebase_a_checked_case() {
    let r = Review::new(false);
    r.approve();
    let result = r.owner.act_approved(Run::Fresh, &r.plan, None, |d, _| {
        edit(&r.owner, |d| d.set(r.row, Part::DIAMETER, 11));
        d.set(r.row, Part::RELEASED, true)
    });
    assert!(result.is_err());
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn expiry_during_the_draft_refuses_publication() {
    let r = Review::new(false);
    r.approve();
    assert_eq!(r.plan.deadline(), Some(part().expires));
    let result = r.owner.act_approved(Run::Fresh, &r.plan, None, |d, _| {
        r.clock.advance(Duration::from_micros(10)).unwrap();
        d.set(r.row, Part::RELEASED, true)
    });
    assert!(result.is_err());
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn persisted_approval_matches_the_lean_vector() {
    let mut seen = Vec::new();
    for scenario in 0..7 {
        let r = Review::new(true);
        if scenario == 5 {
            for _ in 0..2 {
                r.voters[0].branches().approve(r.plan.proposal()).unwrap();
            }
        } else {
            r.approve();
        }
        match scenario {
            1 => edit(&r.owner, |d| d.set(r.row, Part::COLOR, 1)),
            2 => edit(&r.owner, |d| d.set(r.row, Part::DIAMETER, 11)),
            3 => {
                edit(&r.owner, |d| d.set(r.row, Part::ANALYSIS, 8));
                edit(&r.owner, |d| d.set(r.row, Part::ANALYSIS, 7));
            }
            4 => {
                r.clock.advance(Duration::from_micros(10)).unwrap();
            }
            6 => edit(&r.owner, |d| d.set(r.row, Part::MARGIN, 1)),
            _ => {}
        }
        let r = r.reopen();
        let run = Run::Keyed {
            key: RunKey::unbounded([9; 32]),
            request: [8; 32],
        };
        let landed = matches!(r.land(run), Ok(Acted::Executed(..)));
        assert_eq!(landed, r.owner.pin().unwrap().row(r.row).unwrap().released);
        if scenario == 3 {
            assert!(r.owner.preview_action(r.row.id(), r.input).is_err());
            assert_eq!(
                r.progress(&r.plan).reason,
                Some(ReadinessReason::AnswerNotCurrent)
            );
        }
        seen.push(u8::from(landed));
    }
    let lean =
        include_str!("../../../../proofs/lean/composition/durable_answers/ApprovedCase.lean");
    let vector = lean
        .split_once("def caseVector : List Nat := ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    assert_eq!(format!("{seen:?}"), vector);
}

#[test]
fn a_different_human_value_on_the_same_asking_row_cannot_inherit_votes() {
    let r = Review::new(true);
    r.approve();
    r.owner
        .history()
        .undo(&r.owner.branch_head().unwrap())
        .unwrap();
    assert!(r.owner.preview_action(r.row.id(), r.input).is_err());
    plant::supply(&r.owner, r.row, r.input.analysis.unwrap(), 8);
    assert_ne!(r.preview().digest(), r.plan.digest());
    assert!(!r.progress(&r.plan).met());
    assert!(r.land(Run::Fresh).is_err());
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn first_embedded_deadline_closes_the_plan_before_its_row_expires() {
    let r = Review::new(true);
    r.approve();
    assert_eq!(
        r.plan.deadline(),
        Some(Timestamp::from_unix_micros(1_000_005))
    );
    let r = r.reopen();
    r.clock.advance(Duration::from_micros(5)).unwrap();
    assert_eq!(
        r.progress(&r.plan).reason,
        Some(ReadinessReason::CaseExpired)
    );
    assert_eq!(
        r.land(Run::Fresh).unwrap_err().kind(),
        worth_query_host::RefusalKind::StalePlan
    );
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn the_installed_case_and_canonical_input_are_required() {
    assert!(Home::<Plant>::open(RamMedia::new(&RamDisk::new()), config_at(clock())).is_err());
    let r = Review::new(false);
    r.approve();
    let different = r
        .owner
        .preview_action(r.row.id(), Release { lot: 9, ..r.input })
        .unwrap();
    assert_ne!(r.plan.digest(), different.digest());
    assert!(r
        .owner
        .act_approved(Run::Fresh, &different, None, |d, _| d.set(
            r.row,
            Part::RELEASED,
            true
        ))
        .is_err());
    edit(&r.owner, |d| d.delete(r.row));
    let progress = r.progress(&r.plan);
    assert_eq!(progress.verdict, GateReadiness::Unknown);
    assert!(progress.approvers.is_empty());
    assert!(r.land(Run::Fresh).is_err());
}

#[test]
fn a_case_quorum_cannot_authorize_branch_publication() {
    let r = Review::new(false);
    r.approve();
    let source = r.owner.branches().create("work").unwrap();
    let result = r.owner.preview_branch_action(
        source,
        r.row.id(),
        r.input,
        &worth_query_host::BranchIntent::default(),
    );
    assert!(matches!(
        result,
        Err(Error::Unsupported {
            item: "release.land",
            ..
        })
    ));
    assert!(r.progress(&r.plan).met());
}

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
    let reviewer = super::fixture::entrant(&r.home, "limited");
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
