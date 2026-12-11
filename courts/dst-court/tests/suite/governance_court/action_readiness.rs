//! Compare the entire readiness view with and without another principal's
//! approval, including a replacement, a revocation and a stale plan.

use std::sync::Arc;

use dst_court::{Matrix, Rng};
use worth_query_host::{
    Ability, Acted, ActionReadiness, ApprovalDiscard, GateReadiness, GrantTarget, RamDisk, Run,
    MAIN,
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
            let label = i64::try_from(rng.index(1000)).unwrap();
            let own = rng.chance(1, 2);
            trace.op(step, format!("label {label}, own approval {own}"));
            assert_eq!(observe(label, own, false), observe(label, own, true));
        }
    });
}

fn observe(label: i64, own: bool, hidden: bool) -> Vec<ActionReadiness> {
    let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
    let admin = home.session(administrator(&home, MAIN)).unwrap();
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
        home.session(who).unwrap()
    };
    let reader = reviewer("reader");
    let other = reviewer("other");
    let (folder, _) = admin
        .act::<Edit, _>(Run::Fresh, admin.principal(), None, |w| {
            w.insert(Folder { label: 0 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let id = folder.id();
    let input = || Revise { label };
    let plan = reader.preview_action(id, input()).unwrap();
    let mut transcript = Vec::new();
    let mut observe = || {
        let view = reader.action_readiness_for(id, input(), plan).unwrap();
        assert_eq!(view.verdict, GateReadiness::Unknown);
        transcript.push(view);
    };
    if own {
        reader.approve_action(id, input(), plan).unwrap();
    }
    observe();
    if hidden {
        other.approve_action(id, input(), plan).unwrap();
    }
    observe();
    let full = admin.action_readiness_for(id, input(), plan).unwrap();
    assert_eq!(full.approvers.len(), usize::from(own) + usize::from(hidden));
    assert_eq!(full.verdict == GateReadiness::Pass, own || hidden);
    if hidden {
        let changed = || Revise { label: label + 1 };
        let next = other.preview_action(id, changed()).unwrap();
        other.approve_action(id, changed(), next).unwrap();
        let stale = admin.action_readiness_for(id, input(), plan).unwrap();
        assert_eq!(stale.discarded[0].1, ApprovalDiscard::PlanChanged);
    }
    observe();
    if hidden {
        other.approve_action(id, input(), plan).unwrap();
    }
    home.governance()
        .deactivate_principal(other.principal())
        .unwrap();
    observe();
    if hidden {
        let after = admin.action_readiness_for(id, input(), plan).unwrap();
        assert_eq!(after.discarded[0].1, ApprovalDiscard::Inactive);
    }
    transcript
}

#[test]
fn a_withheld_subject_change_keeps_the_same_unknown_readiness() {
    use super::super::governed_home::Item;

    let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
    let admin = home.session(administrator(&home, MAIN)).unwrap();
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
    let reader = home.session(who).unwrap();
    let (item, _) = admin
        .act::<Edit, _>(Run::Fresh, admin.principal(), None, |w| {
            w.insert(Item { amount: 1, cost: 2 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let input = || Revise { label: 1 };
    let plan = admin.preview_action(item.id(), input()).unwrap();
    let observe = || {
        assert!(reader.preview_action(item.id(), input()).is_err());
        reader
            .action_readiness_for(item.id(), input(), plan)
            .unwrap()
    };
    let before = observe();
    assert_eq!(before.verdict, GateReadiness::Unknown);
    admin
        .act::<Edit, _>(Run::Fresh, item.id(), None, |w| w.set(item, Item::COST, 3))
        .unwrap();
    assert_ne!(plan, admin.preview_action(item.id(), input()).unwrap());
    assert_eq!(before, observe());
}
