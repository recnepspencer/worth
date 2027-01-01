//! An action on a branch forked off `MAIN` may decide on an effect `MAIN`
//! sent, inside its own attempt: the ledger row and the actor's right to
//! enter `MAIN` join its read set, so a settlement or a revocation landing
//! before the seal runs it again and refuses it. An actor that may not
//! enter the origin is refused for that right, alike whether or not the
//! effect was ever sent; one that may enter it is told the effect closed.

use std::sync::atomic::Ordering;
use worth_authz::Error::MissingRight;
use worth_query_decl::{Ability, EntityId};
use worth_query_host::{BranchId, Error, Grant, GrantTarget, Home, Session, MAIN};

use super::effect_standing_races::{spine, Finishes};
use super::effects_and_schedules::{
    ops_with_hooks, ticket, Edit, Ops, OpsEditOp, OpsHooks, OpsNotifyOp, SendEffect,
};
use super::fixture::{clock, rights_on, EDITOR};

/// A home whose `MAIN` sent one effect, and a fork of `MAIN` the on-call
/// editor stands on; answers the effect's id.
fn forked() -> (Home<Ops>, OpsHooks, Session<Ops>, BranchId, u64) {
    forked_twin(None)
}

/// [`forked`], or with `unsent`, its twin whose `MAIN` sent nothing and
/// the id its effect would have had.
fn forked_twin(unsent: Option<u64>) -> (Home<Ops>, OpsHooks, Session<Ops>, BranchId, u64) {
    let hooks = OpsHooks::default();
    let (home, session, _) = ops_with_hooks(&clock(), hooks.clone());
    let _row = ticket(&session);
    let id = match unsent {
        Some(id) => id,
        None => {
            let (_, sent) = session
                .observe_publication(|session| {
                    session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 1 }))
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            sent.effects()[0]
        }
    };
    let intake = session.branches().create("intake").unwrap();
    session.branches().switch(intake).unwrap();
    (home, hooks, session, intake, id)
}

/// Requires effect `id` live from `origin` in one action, running `race`
/// between the check and the seal of its first attempt. Answers the
/// outcome and how many attempts ran.
fn decide(
    session: &Session<Ops>,
    hooks: &OpsHooks,
    (id, origin): (u64, BranchId),
    race: Option<impl FnOnce() + Send>,
) -> (Result<(), Error>, u32) {
    hooks.edit_runs.store(0, Ordering::SeqCst);
    let pause = race.is_some();
    let input = Edit::one(OpsEditOp::RequireCurrentEffect {
        effect: id,
        branch: origin.get(),
        pause,
    });
    let acted = match race {
        None => session.act(input),
        Some(race) => std::thread::scope(|scope| {
            let running = scope.spawn(|| session.act(input));
            hooks.edit_pause.wait_entered();
            race();
            hooks.edit_pause.release();
            running.join().unwrap()
        }),
    };
    let runs = hooks.edit_runs.load(Ordering::SeqCst) as u32;
    (acted.map(drop).map_err(worth_query_host::Error::from), runs)
}

fn closed(effect: u64) -> worth_relational::Error {
    worth_relational::Error::EffectClosed { effect }
}

/// Refused for a right to read `origin`, which `who` does not hold.
fn barred(refused: Result<(), Error>, who: EntityId, origin: BranchId) -> bool {
    let Err(worth_query_runtime::ErrorInner::Authz(missing)) =
        refused.map_err(worth_query_runtime::error_into_inner)
    else {
        return false;
    };
    let MissingRight {
        principal,
        ability,
        target,
    } = *missing
    else {
        return false;
    };
    (principal, target) == (who, GrantTarget::Branch(origin))
        && matches!(ability, Ability::Enter | Ability::Read)
}

/// A principal holding editor rights on `branch` alone.
fn outsider(home: &Home<Ops>, branch: BranchId) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(b"outsider", true))
        .unwrap()
        .0;
    let target = GrantTarget::Branch(branch);
    let id = worth_query_host::grant_named(b"outsider@intake");
    home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(target, EDITOR), target)))
        .unwrap();
    who
}

#[test]
fn a_live_effect_of_the_origin_passes_and_any_other_refuses_alike() {
    let (home, hooks, session, intake, id) = forked();
    assert_eq!(
        decide(&session, &hooks, (id, MAIN), None::<fn()>).0.ok(),
        Some(())
    );
    assert_eq!(
        spine(decide(&session, &hooks, (id, intake), None::<fn()>).0),
        closed(id)
    );
    assert_eq!(
        spine(decide(&session, &hooks, (id + 1, MAIN), None::<fn()>).0),
        closed(id + 1)
    );
    let unknown = BranchId::new(u64::MAX);
    let refused = decide(&session, &hooks, (id, unknown), None::<fn()>).0;
    assert!(barred(refused, session.principal(), unknown));
    worth_query_ops::OpsHome::new(&home)
        .drive_effects(&Finishes, 1)
        .unwrap();
    assert_eq!(
        spine(decide(&session, &hooks, (id, MAIN), None::<fn()>).0),
        closed(id)
    );
}

#[test]
fn an_origin_the_actor_may_not_enter_refuses_as_an_unsent_effect() {
    let refusal = |unsent: Option<u64>| {
        let (home, hooks, _, intake, id) = forked_twin(unsent);
        let who = outsider(&home, intake);
        let session = home.session(who).unwrap();
        session.branches().switch(intake).unwrap();
        let (refused, runs) = decide(&session, &hooks, (id, MAIN), None::<fn()>);
        let told = format!("{refused:?}");
        assert!(barred(refused, who, MAIN), "{told}");
        (told, runs, id)
    };
    let live = refusal(None);
    assert_eq!(live, refusal(Some(live.2)));
}

#[test]
fn a_settlement_mid_attempt_reruns_and_refuses() {
    let (home, hooks, session, _, id) = forked();
    let (refused, runs) = decide(
        &session,
        &hooks,
        (id, MAIN),
        Some(|| {
            worth_query_ops::OpsHome::new(&home)
                .drive_effects(&Finishes, 1)
                .unwrap();
        }),
    );
    assert_eq!((spine(refused), runs), (closed(id), 2));
}

#[test]
fn revoking_entry_to_the_origin_mid_attempt_reruns_and_refuses() {
    let (home, hooks, session, intake, id) = forked();
    let (refused, runs) = decide(
        &session,
        &hooks,
        (id, MAIN),
        Some(|| {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Branch(MAIN),
                    worth_query_host::grant_named(b"oncall@main"),
                )
            })
            .unwrap();
        }),
    );
    assert_eq!(runs, 2);
    assert!(barred(refused, session.principal(), MAIN));
    // The fork kept its own copy of the grant: only the origin closed.
    assert_eq!(
        spine(decide(&session, &hooks, (id, intake), None::<fn()>).0),
        closed(id)
    );
}

#[test]
fn deleting_the_origin_mid_attempt_reruns_and_refuses() {
    let hooks = OpsHooks::default();
    let (home, actor, who) = ops_with_hooks(&clock(), hooks.clone());
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_feature(&actor, "sending")
        .unwrap();
    let target = GrantTarget::Branch(branch);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"delete"),
            who,
            worth_query_decl::Rights::of(&[worth_query_decl::Ability::Delete]),
            target,
        ))
    })
    .unwrap();
    let sender = home.session(who).unwrap();
    sender.branches().switch(branch).unwrap();
    let _row = ticket(&sender);
    let (_, receipt) = sender
        .observe_publication(|session| {
            session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 1 }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let id = receipt.effects()[0];
    let (refused, runs) = decide(
        &actor,
        &hooks,
        (id, branch),
        Some(|| {
            home.session(who)
                .unwrap()
                .branches()
                .delete("sending")
                .unwrap();
        }),
    );
    assert_eq!(runs, 2);
    assert!(barred(refused, actor.principal(), branch));
}

#[test]
fn undoing_the_emitting_commit_mid_attempt_reruns_and_refuses() {
    let hooks = OpsHooks::default();
    let (home, sender, who) = ops_with_hooks(&clock(), hooks.clone());
    let row = ticket(&sender);
    let (_, receipt) = sender
        .observe_publication(|session| {
            session.act(SendEffect {
                ops: worth_query_decl::BoundedVec::new(vec![
                    OpsNotifyOp::SetTicketSent {
                        ticket: row,
                        sent: 1,
                    },
                    OpsNotifyOp::SendOpsEffect { operation: 1 },
                ])
                .unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let id = receipt.effects()[0];
    let intake = sender.branches().create("intake").unwrap();
    let actor = home.session(who).unwrap();
    actor.branches().switch(intake).unwrap();
    let (refused, runs) = decide(
        &actor,
        &hooks,
        (id, MAIN),
        Some(|| {
            sender
                .history()
                .undo(&sender.branch_head().unwrap())
                .unwrap();
        }),
    );
    assert_eq!((spine(refused), runs), (closed(id), 2));
}
