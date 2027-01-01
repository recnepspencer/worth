//! Compare the entire readiness view with and without another principal's
//! approval, including a replacement, a revocation and a stale plan.

use std::sync::Arc;

use dst_court::{Matrix, Rng};
use worth_query_decl::Ability;
use worth_query_host::{ApprovalDiscard, ApprovalOutcome, GrantTarget, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::{ApprovalProgress, GateReadiness, ReadinessReason};

use super::super::governed_home::{
    administrator, allow, open, register, InsertFolder, InsertItem, Revise, SetClock, SetItemCost,
    OPEN, START,
};
use super::super::matrix_run::run_matrix;
use worth_query_ops::OpsReadinessExt;

const MATRIX: Matrix = Matrix::new("hidden_approvals_preserve_the_readiness_view", 8, 8);

#[test]
fn hidden_approvals_preserve_the_readiness_view() {
    run_matrix(&MATRIX, |seed, steps, trace| {
        let mut rng = Rng::new(seed);
        for step in 0..steps {
            let label = i64::try_from(rng.index(1000)).expect("a label below 1000 fits in i64");
            let own = rng.chance(1, 2);
            trace.op(step, format!("label {label}, own approval {own}"));
            assert_eq!(observe(label, own, false), observe(label, own, true));
        }
    });
}

fn observe(label: i64, own: bool, hidden: bool) -> Vec<ApprovalProgress> {
    let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
    let admin = home
        .session(administrator(&home, MAIN))
        .expect("the administrator session opens");
    let reviewer = |name| {
        let who = register(&home, name);
        allow(&home, name, who, &[Ability::Read], GrantTarget::Scope(OPEN));
        allow(
            &home,
            &format!("{name}.branch"),
            who,
            &[Ability::Enter, Ability::Read, Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
        home.session(who).expect("the reviewer session opens")
    };
    let reader = reviewer("reader");
    let other = reviewer("other");
    let folder = admin
        .act(InsertFolder { scope: 0, label: 0 })
        .expect("the folder is committed");
    let input = || Revise { folder, label };
    let plan = reader
        .plan(input())
        .expect("the reader can preview the folder revision");
    let mut transcript = Vec::new();
    let mut observe = || {
        let view = reader
            .branches()
            .approval_readiness(plan.proposal().expect("approval required"))
            .expect("the reader can request readiness")
            .details()
            .approvals[0]
            .1
            .clone();
        assert_eq!(view.verdict, GateReadiness::Unknown);
        assert_eq!(view.reason, Some(ReadinessReason::AccountIdentitiesHidden));
        transcript.push(view);
    };
    if own {
        assert_eq!(
            reader
                .branches()
                .approve(plan.proposal().expect("approval required"))
                .map(|vote| vote.outcome())
                .expect("the reader can vote"),
            ApprovalOutcome::Counted
        );
    }
    observe();
    if hidden {
        other
            .branches()
            .approve(plan.proposal().expect("approval required"))
            .map(|vote| vote.outcome())
            .expect("the other reviewer can approve the revision");
    }
    if own {
        assert_eq!(
            reader
                .branches()
                .approve(plan.proposal().expect("approval required"))
                .map(|vote| vote.outcome())
                .expect("the reader can vote"),
            ApprovalOutcome::AlreadyCounted
        );
    }
    observe();
    let full = admin
        .branches()
        .approval_readiness(plan.proposal().expect("approval required"))
        .expect("the administrator sees the full tally")
        .details()
        .approvals[0]
        .1
        .clone();
    assert_eq!(full.approvers.len(), usize::from(own) + usize::from(hidden));
    assert_eq!(full.verdict == GateReadiness::Pass, own || hidden);
    if hidden {
        let changed = || Revise {
            folder,
            label: label + 1,
        };
        let next = other
            .plan(changed())
            .expect("the other reviewer can preview the changed input");
        other
            .branches()
            .approve(next.proposal().expect("approval required"))
            .map(|vote| vote.outcome())
            .expect("the changed input replaces the earlier approval");
        let stale = admin
            .branches()
            .approval_readiness(plan.proposal().expect("approval required"))
            .expect("the administrator can inspect the stale approval")
            .details()
            .approvals[0]
            .1
            .clone();
        assert_eq!(stale.discarded[0].1, ApprovalDiscard::PlanChanged);
    }
    observe();
    if hidden {
        other
            .branches()
            .approve(plan.proposal().expect("approval required"))
            .map(|vote| vote.outcome())
            .expect("the other reviewer can approve the original input again");
    }
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .deactivate_principal(other.principal())
        .expect("the other reviewer is deactivated");
    observe();
    if hidden {
        let after = admin
            .branches()
            .approval_readiness(plan.proposal().expect("approval required"))
            .expect("the administrator can inspect the inactive approval")
            .details()
            .approvals[0]
            .1
            .clone();
        assert_eq!(after.discarded[0].1, ApprovalDiscard::Inactive);
    }
    transcript
}

#[test]
fn a_withheld_subject_change_keeps_the_same_unknown_readiness() {
    let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
    let admin = home
        .session(administrator(&home, MAIN))
        .expect("the administrator session opens");
    let who = register(&home, "reader");
    allow(
        &home,
        "open",
        who,
        &[Ability::Read],
        GrantTarget::Scope(OPEN),
    );
    allow(
        &home,
        "enter",
        who,
        &[Ability::Enter, Ability::ReadSensitive],
        GrantTarget::Branch(MAIN),
    );
    let reader = home.session(who).expect("the reader session opens");
    let item = admin
        .act(InsertItem {
            scope: 0,
            amount: 1,
            cost: 2,
        })
        .expect("the item is committed");
    let input = || crate::suite::governed_home::ReviseItem { item, label: 1 };
    let plan = admin
        .plan(input())
        .expect("the administrator can preview the item");
    let observe = || {
        assert!(reader.plan(input()).is_err());
        reader
            .branches()
            .approval_readiness(plan.proposal().expect("approval required"))
            .expect("a withheld cost still permits a readiness request")
            .details()
            .approvals[0]
            .1
            .clone()
    };
    let before = observe();
    assert_eq!(before.verdict, GateReadiness::Unknown);
    assert_eq!(before.reason, Some(ReadinessReason::SubjectUnavailable));
    admin
        .act(SetItemCost { item, cost: 3 })
        .expect("the cost change commits");
    assert_ne!(
        plan.digest(),
        admin
            .plan(input())
            .expect("the administrator can preview the changed item")
            .digest()
    );
    assert_eq!(before, observe());
}
