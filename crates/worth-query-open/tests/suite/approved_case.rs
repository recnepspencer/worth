//! The approval account survives crash recovery. A later attempt evaluates
//! the case on its own branch root and must still justify every answer.
use worth_query_ops::OpsReadinessExt;
mod plant;
use super::fixture::{clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER};
use plant::{ask, edit, open, part, Plan, Plant, PlantHooks, PlantOp, Release, Row, User};
use std::{sync::Arc, time::Duration};
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{ApprovalDiscard, ApprovalOutcome, Home, IdempotencyKey};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::{ApprovalProgress, GateReadiness, ReadinessReason};

struct Review {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    hooks: PlantHooks,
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
        let (home, hooks) = open(&disk, clock.clone());
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let voters = ["qa", "safety"].map(|name| {
            home.session(principal(&home, name, &[Ability::Read, Ability::Approve]))
                .unwrap()
        });
        let row = edit(&owner, vec![PlantOp::InsertPart { until_micros: None }]).parts[0];
        let mut input = Release {
            part: row,
            lot: 8,
            analysis: None,
            links: None,
            limit: None,
        };
        if let Some(links) = links {
            let other = edit(
                &owner,
                vec![PlantOp::InsertPart {
                    until_micros: Some(1_000_005),
                }],
            )
            .parts[0];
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
        let plan = owner.plan(input.clone()).unwrap();
        Self {
            disk,
            clock,
            hooks,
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
                    .approve(self.plan.proposal().unwrap())
                    .unwrap()
                    .outcome(),
                ApprovalOutcome::Counted
            );
        }
    }
    fn preview(&self) -> Plan {
        self.owner.plan(self.input.clone()).unwrap()
    }
    fn progress(&self, plan: &Plan) -> ApprovalProgress {
        self.owner
            .branches()
            .approval_readiness(plan.proposal().unwrap())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
    }
    fn land(
        &self,
        run: Option<worth_query_host::IdempotencyKey>,
    ) -> Result<(), worth_query_host::Error> {
        self.owner.execute(
            &match run {
                Some(key) => self.plan.clone().keyed(key),
                None => self.plan.clone(),
            },
            None,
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
        let (home, hooks) = open(&self.disk, self.clock.clone());
        Self {
            owner: home.session(owner).unwrap(),
            voters: voters.map(|id| home.session(id).unwrap()),
            home,
            hooks,
            ..self
        }
    }
}

#[test]
fn votes_survive_a_thousand_edits_and_equal_output_after_reopen() {
    let r = Review::new(false);
    r.approve();
    let other = edit(&r.owner, vec![PlantOp::InsertPart { until_micros: None }]).parts[0];
    for color in 1..=1_000 {
        edit(&r.owner, vec![PlantOp::SetColor { row: other, color }]);
        assert_eq!(r.preview().digest(), r.plan.digest());
    }
    edit(
        &r.owner,
        vec![
            PlantOp::SetColor {
                row: r.row,
                color: 99,
            },
            PlantOp::SetMargin {
                row: r.row,
                margin: 2,
            },
        ],
    );
    let r = r.reopen();
    let fresh = r.preview();
    assert_eq!(fresh.digest(), r.plan.digest());
    let ready = r.progress(&fresh);
    assert!(ready.met());
    assert_eq!(ready.approvers.len(), 2);
    assert!(ready.discarded.is_empty());
    r.land(None).unwrap();
    assert!(r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn supersession_names_only_a_disclosed_changed_output() {
    for hidden in [false, true] {
        let r = Review::new(false);
        r.approve();
        edit(
            &r.owner,
            vec![if hidden {
                PlantOp::SetPrivate {
                    row: r.row,
                    private: 2,
                }
            } else {
                PlantOp::SetDiameter {
                    row: r.row,
                    diameter: 11,
                }
            }],
        );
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
        assert!(r.voters[0]
            .branches()
            .approve(r.plan.proposal().unwrap())
            .is_err());
        for voter in &r.voters {
            voter
                .branches()
                .approve(current.proposal().unwrap())
                .unwrap();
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
    {
        let home = r.home.clone();
        let owner_id = r.owner.principal();
        let row = r.row;
        *r.hooks.on_release.lock().unwrap() = Some(Box::new(move || {
            edit(
                &home.session(owner_id)?,
                vec![PlantOp::SetDiameter { row, diameter: 11 }],
            );
            Ok(())
        }));
    }
    let result = r.owner.execute(&r.plan, None);
    *r.hooks.on_release.lock().unwrap() = None;
    assert!(result.is_err());
    assert!(!r.owner.pin().unwrap().row(r.row).unwrap().released);
}

#[test]
fn expiry_during_the_draft_refuses_publication() {
    let r = Review::new(false);
    r.approve();
    assert_eq!(r.plan.deadline(), Some(part().expires));
    {
        let clock = r.clock.clone();
        *r.hooks.on_release.lock().unwrap() = Some(Box::new(move || {
            clock.advance(Duration::from_micros(10)).unwrap();
            Ok(())
        }));
    }
    let result = r.owner.execute(&r.plan, None);
    *r.hooks.on_release.lock().unwrap() = None;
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
                r.voters[0]
                    .branches()
                    .approve(r.plan.proposal().unwrap())
                    .unwrap();
            }
        } else {
            r.approve();
        }
        match scenario {
            1 => {
                edit(
                    &r.owner,
                    vec![PlantOp::SetColor {
                        row: r.row,
                        color: 1,
                    }],
                );
            }
            2 => {
                edit(
                    &r.owner,
                    vec![PlantOp::SetDiameter {
                        row: r.row,
                        diameter: 11,
                    }],
                );
            }
            3 => {
                edit(
                    &r.owner,
                    vec![PlantOp::SetAnalysis {
                        row: r.row,
                        analysis: 8,
                    }],
                );
                edit(
                    &r.owner,
                    vec![PlantOp::SetAnalysis {
                        row: r.row,
                        analysis: 7,
                    }],
                );
            }
            4 => {
                r.clock.advance(Duration::from_micros(10)).unwrap();
            }
            6 => {
                edit(
                    &r.owner,
                    vec![PlantOp::SetMargin {
                        row: r.row,
                        margin: 1,
                    }],
                );
            }
            _ => {}
        }
        let r = r.reopen();
        let run = Some(IdempotencyKey::unbounded([9; 32]));
        let landed = r.land(run).is_ok();
        assert_eq!(landed, r.owner.pin().unwrap().row(r.row).unwrap().released);
        if scenario == 3 {
            assert!(r.owner.plan(r.input.clone()).is_err());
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
    assert!(r.owner.plan(r.input.clone()).is_err());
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
    let expired = r.land(None).unwrap_err();
    assert_eq!(expired.kind(), worth_query_host::RefusalKind::StalePlan);
    assert_eq!(
        expired.stale_plan_reason(),
        Some(worth_query_host::StalePlanReason::Expired)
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
        .plan(Release {
            lot: 9,
            ..r.input.clone()
        })
        .unwrap();
    assert_ne!(r.plan.digest(), different.digest());
    assert!(r.owner.execute(&different, None).is_err());
    edit(&r.owner, vec![PlantOp::DeletePart { row: r.row }]);
    let progress = r.progress(&r.plan);
    assert_eq!(progress.verdict, GateReadiness::Unknown);
    let readiness = r
        .owner
        .branches()
        .approval_readiness(r.plan.proposal().unwrap())
        .unwrap();
    assert_eq!(readiness.verdict(), GateReadiness::Unknown);
    assert!(!readiness.is_ready());
    assert_eq!(readiness.rules()[0].1.verdict, GateReadiness::Unknown);
    assert!(progress.approvers.is_empty());
    assert!(r.land(None).is_err());
}

#[test]
fn a_case_quorum_cannot_authorize_branch_publication() {
    let r = Review::new(false);
    r.approve();
    let source = r.owner.branches().create("work").unwrap();
    let result = r.owner.branches().plan(source, r.input.clone());
    assert!(matches!(
        result,
        Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
    ));
    assert!(r.progress(&r.plan).met());
}

mod disclosure;
