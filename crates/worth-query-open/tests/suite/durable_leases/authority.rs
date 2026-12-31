//! A lease is a Home row. Only MAIN supplies its authority.

use worth_query_host::SnapshotRead;
use worth_query_host::MAIN;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::super::fixture::org::{OrgOp, Organize, TEAM_B};
use super::{
    acquire_op, office, organize, owner_grant, release_op, renew_op, staff, text, Ability,
    EntityId, Error, GrantTarget, Home, Org, Session, TTL,
};

fn team_editor(home: &Home<Org>) -> Session<Org> {
    let who = staff(home, "editor", &[]);
    owner_grant(
        home,
        "editor@b",
        who,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(TEAM_B),
    );
    home.session(who).unwrap()
}

fn hidden<T: std::fmt::Debug>(result: Result<T, Error>, named: EntityId) {
    assert!(
        matches!(result, Err(ref __e) if __e.not_found() == Some(named)),
        "{result:?}"
    );
}

#[test]
fn a_fork_local_placement_cannot_disclose_release_or_take_over_a_main_lease() {
    let o = office();
    let editor = team_editor(&o.home);
    let early = editor.branches().create("early").unwrap();
    let subject = super::place(&o.home, &o.admin, "private");
    let s = subject.id();
    let first = organize(&o.admin, Organize::one(acquire_op(s, o.holder, None, TTL)))
        .unwrap()
        .leases[0];
    hidden(editor.pin().and_then(|pin| pin.lease(s)), s);

    editor.branches().switch(early).unwrap();
    organize(
        &editor,
        Organize::one(OrgOp::PlaceEmployee {
            scope: Some(TEAM_B.get()),
            who_bytes: s.to_le_bytes(),
            name: text("local"),
        }),
    )
    .unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(pin.view(subject).unwrap().name, text("local"));
    assert!(editor.can(Ability::Write, GrantTarget::Entity(s)).unwrap());
    hidden(editor.pin().and_then(|pin| pin.lease(s)), s);
    hidden(pin.lease(s), s);
    hidden(organize(&editor, Organize::one(renew_op(s, 1, TTL * 2))), s);
    hidden(organize(&editor, Organize::one(release_op(s, 1))), s);
    assert_eq!(
        o.admin.pin().and_then(|pin| pin.lease(s)).unwrap(),
        Some(first)
    );

    // Even a matching CAS against a legitimately retired generation fails.
    organize(&o.admin, Organize::one(release_op(s, 1))).unwrap();
    hidden(
        organize(
            &editor,
            Organize::one(acquire_op(s, editor.principal(), Some(1), TTL)),
        ),
        s,
    );
    let retired = o.admin.pin().and_then(|pin| pin.lease(s)).unwrap().unwrap();
    assert!(retired.released);
    assert_eq!(retired.generation, 1);
}

#[test]
fn a_fork_reader_needs_current_main_entry_even_with_subject_access() {
    let o = office();
    let s = o.subject.id();
    let first = o.acquire(None).unwrap();
    let reader = o.home.session(o.holder).unwrap();
    let fork = reader.branches().create("copy").unwrap();
    reader.branches().switch(fork).unwrap();
    let pin = reader.pin().unwrap();
    assert_eq!(pin.lease(s).unwrap(), Some(first));
    o.home
        .govern(|tx| {
            tx.revoke(
                GrantTarget::Branch(MAIN),
                worth_query_host::grant_named(b"holder@main"),
            )
        })
        .unwrap();
    assert!(reader.pin().unwrap().view(o.subject).is_ok());
    hidden(reader.pin().and_then(|pin| pin.lease(s)), s);
    hidden(pin.lease(s), s);
}

#[test]
fn a_hidden_placed_holder_refuses_as_an_unregistered_holder() {
    let o = office();
    let editor = team_editor(&o.home);
    let ceo = staff(&o.home, "ceo", &[]);
    organize(
        &editor,
        Organize::one(OrgOp::PlaceEmployee {
            scope: Some(TEAM_B.get()),
            who_bytes: ceo.to_le_bytes(),
            name: text("ceo"),
        }),
    )
    .unwrap();
    let stranger = worth_query_ops::OpsHome::new(&o.home)
        .governance()
        .find_principal(b"stranger")
        .unwrap()
        .0;
    for named in [stranger, ceo] {
        hidden(
            organize(
                &o.admin,
                Organize::one(acquire_op(o.subject.id(), named, None, TTL)),
            ),
            named,
        );
        assert_eq!(o.state(), None);
    }
    assert_eq!(o.acquire(None).unwrap().holder, o.holder);
}

#[test]
fn a_concurrent_hidden_placement_fences_an_unplaced_holder() {
    let o = office();
    let editor = team_editor(&o.home);
    let result = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            organize(
                &o.admin,
                Organize::ops(vec![
                    acquire_op(o.subject.id(), o.holder, None, TTL),
                    OrgOp::Pause,
                ]),
            )
        });
        o.hooks.pause.wait_entered();
        organize(
            &editor,
            Organize::one(OrgOp::PlaceEmployee {
                scope: Some(TEAM_B.get()),
                who_bytes: o.holder.to_le_bytes(),
                name: text("worker"),
            }),
        )
        .unwrap();
        o.hooks.pause.release();
        acting.join().unwrap()
    });
    hidden(result, o.holder);
    assert_eq!(o.state(), None);
    owner_grant(
        &o.home,
        "admin@b",
        o.admin.principal(),
        &[Ability::Read],
        GrantTarget::Scope(TEAM_B),
    );
    assert_eq!(o.acquire(None).unwrap().holder, o.holder);
}
