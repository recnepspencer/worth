//! The approval account survives crash recovery. A later attempt evaluates
//! the case on its own branch root and must still justify every answer.
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionExt;
mod plant;
use super::fixture::{clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER};
use plant::{ask, edit, open, part, part_until, Part, Plan, Plant, Release, Row, User};
use std::{sync::Arc, time::Duration};
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{
    Acted, ApprovalDiscard, ApprovalOutcome, Error, Home, Run, RunKey, SnapshotRead,
};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::{ApprovalProgress, GateReadiness, ReadinessReason};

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
                worth_query_decl::lowering::FieldType::from_value(&worth_value::Value::Entity(
                    limit.id(),
                ))
                .unwrap(),
            );
            if links {
                input.links = Some(plant::ask_links(&owner, row));
            } else {
                input.analysis = Some(ask(&owner, row));
            }
        }
        let plan = owner.plan_action(row, input).unwrap();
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
        self.owner.plan_action(self.row, self.input).unwrap()
    }
    fn progress(&self, plan: &Plan) -> ApprovalProgress {
        self.owner
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
    }
    fn land(&self, run: Option<worth_query_host::RunKey>) -> Result<Acted<()>, Error> {
        self.owner.act(
            {
                let request = Run::approved(&self.plan);
                match run {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |draft, _| draft.set(self.row, Part::RELEASED, true),
        )
    }
    fn reopen(self) -> Self {
        let owner = self.owner.principal();
        let voters = self.voters.each_ref().map(User::principal);
        drop((self.owner, self.voters));
        worth_query_ops::OpsHome::new(&self.home)
            .checkpoint()
            .unwrap();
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
    r.land(None).and_then(Acted::executed).unwrap();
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
        assert!(r.land(None).is_err());
        assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
    }
}

#[test]
fn an_edit_during_execution_cannot_rebase_a_checked_case() {
    let r = Review::new(false);
    r.approve();
    let result = r.owner.act(Run::approved(&r.plan), |d, _| {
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
    let result = r.owner.act(Run::approved(&r.plan), |d, _| {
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
        let run = Some(RunKey::unbounded([9; 32]).with_request([8; 32]));
        let landed = matches!(r.land(run), Ok(Acted::Executed(..)));
        assert_eq!(landed, r.owner.pin().unwrap().row(r.row).unwrap().released);
        if scenario == 3 {
            assert!(r.owner.plan_action(r.row, r.input).is_err());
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
    assert!(r.owner.plan_action(r.row, r.input).is_err());
    plant::supply(&r.owner, r.row, r.input.analysis.unwrap(), 8);
    assert_ne!(r.preview().digest(), r.plan.digest());
    assert!(!r.progress(&r.plan).met());
    assert!(r.land(None).is_err());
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
        r.land(None).unwrap_err().kind(),
        worth_query_host::RefusalKind::StalePlan
    );
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn the_installed_case_and_canonical_input_are_required() {
    assert!(worth_query_open::HomeBuilder::<Plant>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(clock())
    )
    .open()
    .is_err());
    let r = Review::new(false);
    r.approve();
    let different = r
        .owner
        .plan_action(r.row, Release { lot: 9, ..r.input })
        .unwrap();
    assert_ne!(r.plan.digest(), different.digest());
    assert!(r
        .owner
        .act(Run::approved(&different), |d, _| d.set(
            r.row,
            Part::RELEASED,
            true
        ))
        .is_err());
    edit(&r.owner, |d| d.delete(r.row));
    let progress = r.progress(&r.plan);
    assert_eq!(progress.verdict, GateReadiness::Unknown);
    assert!(progress.approvers.is_empty());
    assert!(r.land(None).is_err());
}

#[test]
fn a_case_quorum_cannot_authorize_branch_publication() {
    let r = Review::new(false);
    r.approve();
    let source = r.owner.branches().create("work").unwrap();
    let result = r.owner.plan_branch_action(
        source,
        r.row,
        r.input,
        &worth_query_host::BranchIntent::default(),
    );
    assert!(matches!(
        result,
        Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
    ));
    assert!(r.progress(&r.plan).met());
}

mod disclosure;
