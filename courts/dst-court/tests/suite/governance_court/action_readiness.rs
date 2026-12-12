//! Compare the entire readiness view with and without another principal's
//! approval, including a replacement, a revocation and a stale plan.

use std::sync::Arc;

use dst_court::{Matrix, Rng};
use worth_query_host::{
    Ability, Acted, ActionReadiness, ApprovalDiscard, ApprovalOutcome, GateReadiness, GrantTarget,
    RamDisk, ReadinessReason, Run, MAIN,
};

use super::super::governed_home::{
    administrator, allow, open, register, Edit, Folder, Revise, SetClock, OPEN, START,
};
use super::super::matrix_run::run_matrix;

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

fn observe(label: i64, own: bool, hidden: bool) -> Vec<ActionReadiness> {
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
    let (folder, _) = admin
        .act::<Edit, _>(Run::Fresh, admin.principal(), None, |w| {
            w.insert(Folder { label: 0 })
        })
        .and_then(Acted::executed)
        .expect("the folder is committed");
    let id = folder.id();
    let input = || Revise { label };
    let plan = reader
        .preview_action(id, input())
        .expect("the reader can preview the folder revision");
    let mut transcript = Vec::new();
    let mut observe = || {
        let view = reader
            .action_readiness_for(&plan)
            .expect("the reader can request readiness");
        assert_eq!(view.verdict, GateReadiness::Unknown);
        assert_eq!(view.reason, Some(ReadinessReason::AccountIdentitiesHidden));
        transcript.push(view);
    };
    if own {
        assert_eq!(
            reader.approve_action(&plan).expect("the reader can vote"),
            ApprovalOutcome::Counted
        );
    }
    observe();
    if hidden {
        other
            .approve_action(&plan)
            .expect("the other reviewer can approve the revision");
    }
    if own {
        assert_eq!(
            reader.approve_action(&plan).expect("the reader can vote"),
            ApprovalOutcome::AlreadyCounted
        );
    }
    observe();
    let full = admin
        .action_readiness_for(&plan)
        .expect("the administrator sees the full tally");
    assert_eq!(full.approvers.len(), usize::from(own) + usize::from(hidden));
    assert_eq!(full.verdict == GateReadiness::Pass, own || hidden);
    if hidden {
        let changed = || Revise { label: label + 1 };
        let next = other
            .preview_action(id, changed())
            .expect("the other reviewer can preview the changed input");
        other
            .approve_action(&next)
            .expect("the changed input replaces the earlier approval");
        let stale = admin
            .action_readiness_for(&plan)
            .expect("the administrator can inspect the stale approval");
        assert_eq!(stale.discarded[0].1, ApprovalDiscard::PlanChanged);
    }
    observe();
    if hidden {
        other
            .approve_action(&plan)
            .expect("the other reviewer can approve the original input again");
    }
    home.governance()
        .deactivate_principal(other.principal())
        .expect("the other reviewer is deactivated");
    observe();
    if hidden {
        let after = admin
            .action_readiness_for(&plan)
            .expect("the administrator can inspect the inactive approval");
        assert_eq!(after.discarded[0].1, ApprovalDiscard::Inactive);
    }
    transcript
}

#[test]
fn a_withheld_subject_change_keeps_the_same_unknown_readiness() {
    use super::super::governed_home::Item;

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
    let (item, _) = admin
        .act::<Edit, _>(Run::Fresh, admin.principal(), None, |w| {
            w.insert(Item { amount: 1, cost: 2 })
        })
        .and_then(Acted::executed)
        .expect("the item is committed");
    let input = || Revise { label: 1 };
    let plan = admin
        .preview_action(item.id(), input())
        .expect("the administrator can preview the item");
    let observe = || {
        assert!(reader.preview_action(item.id(), input()).is_err());
        reader
            .action_readiness_for(&plan)
            .expect("a withheld cost still permits a readiness request")
    };
    let before = observe();
    assert_eq!(before.verdict, GateReadiness::Unknown);
    assert_eq!(before.reason, Some(ReadinessReason::SubjectUnavailable));
    admin
        .act::<Edit, _>(Run::Fresh, item.id(), None, |w| w.set(item, Item::COST, 3))
        .expect("the cost change commits");
    assert_ne!(
        plan.digest(),
        admin
            .preview_action(item.id(), input())
            .expect("the administrator can preview the changed item")
            .digest()
    );
    assert_eq!(before, observe());
}
