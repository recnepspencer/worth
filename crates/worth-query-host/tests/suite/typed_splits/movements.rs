//! History moves and naming attempts through sessions with different rights.

use worth_query_host::{
    Ability, Error, Grant, GrantTarget, Home, NameSelection, RamDisk, Resolutions, ResolvedName,
    Rights, ScopeKey, Session, MAIN,
};

use super::{
    edit, grant, open, ordinal, principal, setup, split, Lots, Names, Parcel, Role, Row, EDITOR,
    OWNER,
};

const SECRET: ScopeKey = ScopeKey::new(3);

fn private_row(home: &Home<Lots>, owner: &Session<Lots>) -> Row {
    grant(
        home,
        ("secret", owner.principal()),
        EDITOR,
        GrantTarget::Scope(SECRET),
    );
    edit(owner, |w| w.in_scope(SECRET).insert(Parcel { area: 5 })).unwrap()
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(result, Err(Error::Authz(_))),
        "expected a row authority refusal, got {result:?}"
    );
}

#[test]
fn named_and_unnamed_moves_need_write_but_not_read_at_the_destination() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, plain, other]) = setup(&home);
    let before = s.pin().unwrap().commit();
    refused(edit(&s, |w| w.move_scope(root, SECRET)));
    assert_eq!(s.pin().unwrap().commit(), before);
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));

    grant(
        &home,
        ("move", s.principal()),
        &[Ability::Write],
        GrantTarget::Scope(SECRET),
    );
    // An explicit split must still disclose its new holders at seal.
    refused(edit(&s, |w| {
        let parts = [(ordinal(1), plain), (ordinal(2), other)];
        w.split_entity::<Names, _>(parent, Role::Side, &parts)?;
        w.move_scope(plain, SECRET)
    }));
    assert_eq!(s.pin().unwrap().commit(), before);
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    grant(
        &home,
        ("see", reader.principal()),
        super::VIEWER,
        GrantTarget::Scope(SECRET),
    );
    for row in [plain, root] {
        edit(&s, |w| w.move_scope(row, SECRET)).unwrap();
        assert!(!s.pin().unwrap().exists(row).unwrap());
        assert!(reader.pin().unwrap().exists(row).unwrap());
    }
    assert_eq!(
        reader.pin().unwrap().name_of(root.id()).unwrap(),
        Some(parent)
    );
    refused(reader.history().undo());
    s.history().undo().unwrap();
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    refused(reader.history().redo());
    s.history().redo().unwrap();
    assert!(!s.pin().unwrap().exists(root).unwrap());
    assert_eq!(
        reader.pin().unwrap().name_of(root.id()).unwrap(),
        Some(parent)
    );
}

#[test]
fn split_only_undo_and_redo_need_write_on_the_hidden_child() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, _]) = setup(&home);
    let hidden = private_row(&home, &s);
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    assert!(!peer.pin().unwrap().exists(hidden).unwrap());
    let children = split(&s, parent, a, hidden, false);
    let disclosed = peer
        .pin()
        .unwrap()
        .resolve_name(parent, NameSelection::Exact)
        .unwrap();
    assert_eq!(
        super::identity::answer(disclosed, &[a, hidden]),
        super::identity::vector("viewerVector")
    );
    refused(peer.history().undo());
    assert_eq!(
        s.pin().unwrap().name_of(hidden.id()).unwrap(),
        Some(children[1])
    );
    s.history().undo().unwrap();
    refused(peer.history().redo());
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    s.history().redo().unwrap();
    assert_eq!(s.pin().unwrap().name_of(a.id()).unwrap(), Some(children[0]));
}

#[test]
fn split_only_merge_and_replay_need_the_hidden_holders() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, _]) = setup(&home);
    let hidden = private_row(&home, &s);
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    let fork = s.branches().create("side").unwrap();
    grant(
        &home,
        ("peer fork", peer.principal()),
        OWNER,
        GrantTarget::Branch(fork),
    );
    s.branches().switch(fork).unwrap();
    let children = split(&s, parent, a, hidden, false);
    let change = s.pin().unwrap().commit();
    let branches = peer.branches();
    let base = peer.pin().unwrap().commit();
    refused(branches.cherry_pick(change));
    refused(branches.merge_branch(fork, &Resolutions::new(), None, None));
    assert_eq!(peer.pin().unwrap().commit(), base);
    grant(
        &home,
        ("read only", peer.principal()),
        super::VIEWER,
        GrantTarget::Scope(SECRET),
    );
    assert!(peer.pin().unwrap().exists(hidden).unwrap());
    refused(branches.cherry_pick(change));
    refused(branches.merge_branch(fork, &Resolutions::new(), None, None));
    assert_eq!(peer.pin().unwrap().commit(), base);
    branches.switch(fork).unwrap();
    refused(branches.revert_commit(change));
    assert_eq!(peer.pin().unwrap().commit(), change);
    branches.switch(MAIN).unwrap();
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| w.set(root, Parcel::AREA, 21)).unwrap();
    refused(branches.merge_branch(fork, &Resolutions::new(), None, None));
    assert_eq!(
        peer.pin().unwrap().name_of(root.id()).unwrap(),
        Some(parent)
    );
    s.branches()
        .merge_branch(fork, &Resolutions::new(), None, None)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().name_of(hidden.id()).unwrap(),
        Some(children[1])
    );
}

#[test]
fn removing_the_parents_index_also_requires_its_scope() {
    let home = open(&RamDisk::new());
    let (s, _, [_, a, b]) = setup(&home);
    let hidden = private_row(&home, &s);
    let parent = edit(&s, |w| {
        Ok(w.name_entity(hidden, "lot.names", b"private")?.0)
    })
    .unwrap();
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    let fork = s.branches().create("split").unwrap();
    grant(
        &home,
        ("peer fork", peer.principal()),
        OWNER,
        GrantTarget::Branch(fork),
    );
    s.branches().switch(fork).unwrap();
    split(&s, parent, a, b, false);
    refused(
        peer.branches()
            .merge_branch(fork, &Resolutions::new(), None, None),
    );
    assert_eq!(peer.pin().unwrap().name_of(a.id()).unwrap(), None);
}

#[test]
fn duplicate_birth_discloses_only_a_readable_holder() {
    let home = open(&RamDisk::new());
    let (s, _, [_, a, _]) = setup(&home);
    let hidden = private_row(&home, &s);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let name = edit(&s, |w| Ok(w.name_entity(hidden, "lot.names", b"guess")?.0)).unwrap();
    let attempt = || edit(&peer, |w| w.name_entity(a, "lot.names", b"guess")).unwrap_err();
    assert!(matches!(attempt(), Error::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == name.id())));
    assert_eq!(peer.pin().unwrap().name_of(a.id()).unwrap(), None);
    grant(
        &home,
        ("disclose", peer.principal()),
        super::VIEWER,
        GrantTarget::Scope(SECRET),
    );
    assert!(matches!(attempt(), Error::Relational(inner)
        if matches!(*inner, worth_relational::Error::DuplicateBirth { identity, ref first, .. }
            if identity == name.id() && **first == worth_relational::NameHolder::Entity(hidden.id()))));
    assert_eq!(s.pin().unwrap().name_of(hidden.id()).unwrap(), Some(name));
}

#[test]
fn a_row_deny_hides_only_the_withheld_occurrence() {
    let home = open(&RamDisk::new());
    let (s, _, [_, a, hidden]) = setup(&home);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let (name, _) = edit(&s, |w| w.name_entity(hidden, "lot.names", b"guess")).unwrap();
    deny_read(&home, &peer, hidden);
    let attempt = |key: &[u8]| edit(&peer, |w| w.name_entity(a, "lot.names", key));
    assert!(matches!(attempt(b"guess"), Err(Error::Relational(inner))
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == name.id())));
    edit(&s, |w| w.delete(hidden)).unwrap();
    assert!(matches!(attempt(b"guess"), Err(Error::Relational(inner))
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == name.id())));
    let (fresh, _) = attempt(b"fresh").unwrap();
    assert_eq!(s.pin().unwrap().name_of(a.id()).unwrap(), Some(fresh));
}

fn deny_read(home: &Home<Lots>, peer: &Session<Lots>, hidden: Row) {
    let gov = home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(b"private"),
        peer.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(hidden.id()),
    ))
    .unwrap();
    assert!(!peer.pin().unwrap().exists(hidden).unwrap());
}

#[test]
fn write_alone_cannot_rewind_a_split_the_actor_could_not_author() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    deny_read(&home, &peer, b);
    split(&s, parent, a, b, false);
    refused(peer.history().undo());
    s.history().undo().unwrap();
    refused(peer.history().redo());
}

#[test]
fn a_split_after_an_intervening_commit_records_its_landing_clock() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let other = edit(&peer, |w| w.insert(Parcel { area: 12 })).unwrap();
    let mut intervened = false;
    edit(&s, |w| {
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), b)])?;
        if !intervened {
            intervened = true;
            edit(&peer, |w| w.set(other, Parcel::AREA, 13))?;
        }
        Ok(())
    })
    .unwrap();
    let log = s.commit_log(None, 10).unwrap();
    // A fresh linear history with exactly one action per clock tick.
    let landing = u64::try_from(log.records().len()).unwrap();
    assert_eq!(landing, 4);
    assert_eq!(s.pin().unwrap().row(other).unwrap().area, 13);
    edit(&s, |w| {
        w.delete(a)?;
        w.delete(b)
    })
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { at_commit: landing }
    );
}

#[test]
fn a_split_conflict_is_disclosed_only_with_its_holders_on_both_sides() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let hidden = private_row(&home, &s);
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    let fork = s.branches().create("private choice").unwrap();
    grant(
        &home,
        ("peer fork", peer.principal()),
        OWNER,
        GrantTarget::Branch(fork),
    );
    s.branches().switch(fork).unwrap();
    edit(&s, |w| {
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), hidden)])
    })
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    split(&s, parent, a, b, false);
    let none = Resolutions::new();
    let plan = s.branches().preview_merge(fork, &none).unwrap();
    assert_eq!(plan.conflicts().len(), 1);
    for (target, source) in [(MAIN, fork), (fork, MAIN)] {
        peer.branches().switch(target).unwrap();
        let preview = peer.branches().preview_merge(source, &none).unwrap();
        assert!(preview.conflicts().is_empty());
        assert!(preview.landed().is_some());
        let head = peer.pin().unwrap().commit();
        refused(peer.branches().merge_branch(source, &none, None, None));
        assert_eq!(peer.pin().unwrap().commit(), head);
    }
}

#[test]
fn a_removed_child_with_no_directory_or_index_still_protects_its_lineage() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, _]) = setup(&home);
    grant(
        &home,
        ("secret", s.principal()),
        EDITOR,
        GrantTarget::Scope(SECRET),
    );
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    let child = edit(&s, |w| {
        let hidden = w.in_scope(SECRET).insert(Parcel { area: 7 })?;
        let children = w.split_entity::<Names, _>(
            parent,
            Role::Side,
            &[(ordinal(1), a), (ordinal(2), hidden)],
        )?;
        w.delete(hidden)?;
        Ok(children[1])
    })
    .unwrap();
    refused(peer.history().undo());
    assert!(matches!(
        s.pin()
            .unwrap()
            .resolve_name(child, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { .. }
    ));
}

#[test]
fn nested_split_replay_requires_its_parent_then_reverts_as_one_change() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let branches = s.branches();
    let fork = branches.create("nested").unwrap();
    branches.switch(fork).unwrap();
    let children = split(&s, parent, a, b, false);
    let first = s.pin().unwrap().commit();
    let (c, d, nested) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 5 })?;
        let d = w.insert(Parcel { area: 4 })?;
        let nested = w.split_entity::<Names, _>(
            children[0],
            Role::Side,
            &[(ordinal(17), c), (ordinal(42), d)],
        )?;
        Ok((c, d, nested))
    })
    .unwrap();
    let second = s.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    let before = s.pin().unwrap().commit();
    assert!(
        matches!(branches.cherry_pick(second), Err(Error::Relational(inner))
        if matches!(*inner, worth_relational::Error::MergeConflicts { .. }))
    );
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), before);
    assert_eq!(pin.name_of(root.id()).unwrap(), Some(parent));
    assert!(!pin.exists(c).unwrap());
    assert!(pin.verify_name(nested[0].id().to_bytes()).is_err());
    branches.cherry_pick(first).unwrap();
    branches.cherry_pick(second).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(a.id()).unwrap(), None);
    assert_eq!(pin.name_of(d.id()).unwrap(), Some(nested[1]));
    branches.revert_commit(pin.commit()).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(children[0]));
    assert_eq!(pin.name_of(b.id()).unwrap(), Some(children[1]));
    assert!(pin.verify_name(nested[1].id().to_bytes()).is_err());
}

mod retirement;
