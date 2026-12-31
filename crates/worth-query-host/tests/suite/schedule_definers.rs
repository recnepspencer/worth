//! A preview cannot schedule or run work. A refused firing on production
//! spends its occurrence without blocking another definer.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use worth_query_decl::{Ability, EntityId, EntityRef, Rights};
use worth_query_host::{
    Acted, Grant, GrantTarget, Home, HomeConfig, MissedTicks, RamDisk, RamMedia, Run, Session,
    Temporal, TickSpan, MAIN,
};

use super::effects_and_schedules::{
    builder, enroll, intent, ticket, tickets, File, Notify, Ops, Ticket,
};
use super::fixture::{clock, rights_on, EDITOR, HOME, SCOPE};

fn every_second() -> Temporal {
    Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    }
}

/// Defines schedule `daily` of `File` on `session`'s branch, as its
/// principal.
fn define_daily(session: &Session<Ops>) {
    let subject = ticket(session);
    session
        .act::<File, _>(Run::Fresh, subject.id(), None, |w| {
            w.schedule::<File>(b"daily", every_second())
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// Grants `who` `abilities` on `target`, under `label`.
fn allow(home: &Home<Ops>, who: EntityId, label: &str, abilities: &[Ability], target: GrantTarget) {
    let governance = home.governance();
    let id = governance.grant_id(label.as_bytes());
    governance
        .grant(&Grant::allow(id, who, rights_on(target, abilities), target))
        .unwrap();
}

#[test]
fn a_preview_cannot_replace_or_fire_a_production_schedule() {
    let clock = clock();
    let (home, _) = builder(&clock).open().unwrap();
    // Bob may read `MAIN` to fork it, and write on and delete only his
    // fork; Alice, enrolled after the fork, may write only on `MAIN`.
    let bob = home.governance().register_principal(b"bob").unwrap();
    allow(&home, bob, "bob", EDITOR, GrantTarget::Scope(SCOPE));
    allow(
        &home,
        bob,
        "bob@main",
        &[Ability::Read],
        GrantTarget::Branch(MAIN),
    );
    let on_feature = home.session(bob).unwrap();
    let feature = on_feature.branches().create("feature").unwrap();
    allow(
        &home,
        bob,
        "bob@feature",
        &[Ability::Read, Ability::Write, Ability::Delete],
        GrantTarget::Branch(feature),
    );
    on_feature.branches().switch(feature).unwrap();
    let alice = enroll(&home, "alice");
    let on_main = home.session(alice).unwrap();

    define_daily(&on_main);
    let subject = ticket(&on_feature);
    assert!(on_feature
        .act::<File, _>(Run::Fresh, subject.id(), None, |w| w
            .schedule::<File>(b"daily", every_second()))
        .is_err());
    for branch in [MAIN, feature] {
        assert!(home.tick_schedules(branch).unwrap().is_empty());
    }
    clock.advance(Duration::from_secs(1)).unwrap();
    for (branch, session) in [(MAIN, &on_main), (feature, &on_feature)] {
        let fired = home.tick_schedules(branch).unwrap();
        if branch == feature {
            assert!(fired.is_empty());
            assert_eq!(home.next_wake(branch).unwrap(), None);
            assert_eq!(tickets(session), 1);
            continue;
        }
        assert_eq!(fired.len(), 1, "{branch:?}");
        assert!(fired[0].refused.is_none(), "{branch:?}: {fired:?}");
        assert_eq!(tickets(session), 2, "the subject and one firing");
    }

    // With Bob's branch gone, `MAIN`'s schedule still fires as Alice.
    on_feature.branches().switch(MAIN).unwrap();
    on_feature.branches().delete("feature").unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = home.tick_schedules(MAIN).unwrap();
    assert_eq!(fired.len(), 1);
    assert!(fired[0].refused.is_none(), "{fired:?}");
    assert_eq!(tickets(&on_main), 3);
}

/// A home whose `File` handler updates the row `target` holds, and whose
/// `Notify` handler sends an effect.
fn touching(
    clock: &Arc<worth_query_host::ManualClock>,
) -> (Home<Ops>, Arc<OnceLock<EntityRef<Ticket>>>) {
    let target = Arc::new(OnceLock::<EntityRef<Ticket>>::new());
    let touched = target.clone();
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_host::CursorKey::new([7; 32]),
    );
    let (home, _) = Home::<Ops>::builder(RamMedia::new(&RamDisk::new()), config)
        .on_schedule::<File>(move |w, occurrence| {
            let row = *touched.get().expect("the target is set before any firing");
            let sent = u32::try_from(occurrence.ordinal()).unwrap_or(u32::MAX);
            w.set(row, Ticket::SENT, sent)
        })
        .on_schedule::<Notify>(|w, occurrence| w.send_effect(intent(occurrence.ordinal())))
        .open()
        .unwrap();
    (home, target)
}

#[test]
fn a_definer_who_lost_sight_of_its_row_is_refused_terminally_while_others_fire() {
    let clock = clock();
    let (home, target) = touching(&clock);
    let (alice, bob) = (enroll(&home, "alice"), enroll(&home, "bob"));
    let (as_alice, as_bob) = (home.session(alice).unwrap(), home.session(bob).unwrap());
    let row = ticket(&as_alice);
    target.set(row).unwrap();
    as_alice
        .act::<File, _>(Run::Fresh, row.id(), None, |w| {
            w.schedule::<File>(b"touch", every_second())
        })
        .and_then(Acted::executed)
        .unwrap();
    as_bob
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| {
            w.schedule::<Notify>(b"page", every_second())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(home.tick_schedules(MAIN).unwrap().is_empty());

    // Alice keeps her grants on `MAIN` but is denied the scope her
    // handler's row lives in.
    let denied = home.governance().grant_id(b"alice denied rows");
    let denied = Grant::deny(
        denied,
        alice,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    );
    home.governance().grant(&denied).unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = home.tick_schedules(MAIN).unwrap();
    assert_eq!(fired.len(), 2, "both occurrences are decided: {fired:?}");
    let refused: Vec<_> = fired.iter().filter_map(|f| f.refused.as_ref()).collect();
    assert_eq!(refused.len(), 1, "{fired:?}");
    assert!(
        format!("{:?}", refused[0]).starts_with("UnknownEntity"),
        "{refused:?}"
    );
    assert_eq!(
        home.effects().due_effects(8).unwrap().len(),
        1,
        "Bob's firing sent its effect"
    );

    clock.advance(Duration::from_secs(1)).unwrap();
    let again = home.tick_schedules(MAIN).unwrap();
    assert_eq!(again.len(), 2, "the refused schedule never jams the branch");
    assert_eq!(again.iter().filter(|f| f.refused.is_some()).count(), 1);
    assert_eq!(home.effects().due_effects(8).unwrap().len(), 2);
}
