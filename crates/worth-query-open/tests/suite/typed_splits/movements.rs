//! History moves and naming attempts through sessions with different rights.

use worth_query_decl::{Ability, Rights, ScopeKey};
use worth_query_host::{
    Error, Grant, GrantTarget, Home, NameSelection, ResolvedName, Session, SnapshotRead, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;
use worth_query_ops::OpsSessionExt;

use super::{
    grant, open, open_with_hook, principal, run, setup, split, text, DeleteParcels, InsertParcel,
    Lots, LotsHook, MoveScopes, NameParcel, Role, Row, SetArea, SplitAndMove, SplitDeleteHidden,
    SplitInsertPair, SplitOrdinal, SplitWithIntervene, EDITOR, OWNER,
};

const SECRET: ScopeKey = ScopeKey::__from_raw_storage(3);

fn private_row(home: &Home<Lots>, owner: &Session<Lots>) -> Row {
    grant(
        home,
        ("secret", owner.principal()),
        EDITOR,
        GrantTarget::Scope(SECRET),
    );
    run(
        owner,
        InsertParcel {
            scope: Some(SECRET),
            area: 5,
        },
    )
    .unwrap()
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "expected a row authority refusal, got {result:?}"
    );
}

#[test]
fn named_and_unnamed_moves_need_write_but_not_read_at_the_destination() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, plain, other]) = setup(&home);
    let before = s.pin().unwrap().commit();
    refused(run(
        &s,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![root]).unwrap(),
            scope: SECRET,
        },
    ));
    assert_eq!(s.pin().unwrap().commit(), before);
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));

    grant(
        &home,
        ("move", s.principal()),
        &[Ability::Write],
        GrantTarget::Scope(SECRET),
    );
    // An explicit split must still disclose its new holders at seal.
    refused(run(
        &s,
        SplitAndMove {
            parent: parent.id(),
            plain,
            other,
            scope: SECRET,
        },
    ));
    assert_eq!(s.pin().unwrap().commit(), before);
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    grant(
        &home,
        ("see", reader.principal()),
        super::VIEWER,
        GrantTarget::Scope(SECRET),
    );
    for row in [plain, root] {
        run(
            &s,
            MoveScopes {
                parcels: worth_query_decl::BoundedVec::new(vec![row]).unwrap(),
                scope: SECRET,
            },
        )
        .unwrap();
        assert!(!s.pin().unwrap().exists(row).unwrap());
        assert!(reader.pin().unwrap().exists(row).unwrap());
    }
    assert_eq!(
        reader.pin().unwrap().name_of(root.id()).unwrap(),
        Some(parent)
    );
    refused(reader.history().undo(&reader.branch_head().unwrap()));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    refused(reader.history().redo(&reader.branch_head().unwrap()));
    s.history().redo(&s.branch_head().unwrap()).unwrap();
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
    refused(peer.history().undo(&peer.branch_head().unwrap()));
    assert_eq!(
        s.pin().unwrap().name_of(hidden.id()).unwrap(),
        Some(children[1])
    );
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    refused(peer.history().redo(&peer.branch_head().unwrap()));
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    s.history().redo(&s.branch_head().unwrap()).unwrap();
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
    refused(branches.merge_branch(fork, None, None));
    assert_eq!(peer.pin().unwrap().commit(), base);
    grant(
        &home,
        ("read only", peer.principal()),
        super::VIEWER,
        GrantTarget::Scope(SECRET),
    );
    assert!(peer.pin().unwrap().exists(hidden).unwrap());
    refused(branches.cherry_pick(change));
    refused(branches.merge_branch(fork, None, None));
    assert_eq!(peer.pin().unwrap().commit(), base);
    branches.switch(fork).unwrap();
    refused(branches.revert_commit(change));
    assert_eq!(peer.pin().unwrap().commit(), change);
    branches.switch(MAIN).unwrap();
    s.branches().switch(MAIN).unwrap();
    run(
        &s,
        SetArea {
            parcel: root,
            area: 21,
        },
    )
    .unwrap();
    refused(branches.merge_branch(fork, None, None));
    assert_eq!(
        peer.pin().unwrap().name_of(root.id()).unwrap(),
        Some(parent)
    );
    s.branches().merge_branch(fork, None, None).unwrap();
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
    let parent = run(
        &s,
        NameParcel {
            parcel: hidden,
            scheme: text("lot.names"),
            key: text("private"),
        },
    )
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
    refused(peer.branches().merge_branch(fork, None, None));
    assert_eq!(peer.pin().unwrap().name_of(a.id()).unwrap(), None);
}

fn deny_read(home: &Home<Lots>, peer: &Session<Lots>, hidden: Row) {
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"private"),
            peer.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(hidden.id()),
        ))
    })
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
    refused(peer.history().undo(&peer.branch_head().unwrap()));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    refused(peer.history().redo(&peer.branch_head().unwrap()));
}

#[test]
fn a_split_after_an_intervening_commit_records_its_landing_clock() {
    let hook = LotsHook::default();
    let home = open_with_hook(&RamDisk::new(), hook.clone());
    let (s, parent, [_, a, b]) = setup(&home);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let other = run(
        &peer,
        InsertParcel {
            scope: None,
            area: 12,
        },
    )
    .unwrap();
    hook.set_area_once(home.clone(), peer.principal(), other, 13);
    run(
        &s,
        SplitWithIntervene {
            parent: parent.id(),
            left_index: 1,
            left: a,
            right_index: 2,
            right: b,
        },
    )
    .unwrap();
    let log = s.commit_log(None, 10).unwrap();
    // A fresh linear history with exactly one action per clock tick.
    let landing = u64::try_from(log.records().len()).unwrap();
    assert_eq!(landing, 4);
    assert_eq!(s.pin().unwrap().row(other).unwrap().area, 13);
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a, b]).unwrap(),
        },
    )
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
    run(
        &s,
        SplitOrdinal {
            parent: parent.id(),
            role: Role::Side as u16,
            left_index: 1,
            left: a,
            right_index: 2,
            right: hidden,
        },
    )
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    split(&s, parent, a, b, false);
    let plan = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert_eq!(plan.conflicts().len(), 1);
    for (target, source) in [(MAIN, fork), (fork, MAIN)] {
        peer.branches().switch(target).unwrap();
        let preview = peer
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        assert!(preview.conflicts().is_empty());
        assert!(preview.with_candidate(|_| Ok(())).is_ok());
        let head = peer.pin().unwrap().commit();
        refused(peer.branches().merge_branch(source, None, None));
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
    let child = run(
        &s,
        SplitDeleteHidden {
            parent: parent.id(),
            a,
            scope: SECRET,
        },
    )
    .unwrap();
    refused(peer.history().undo(&peer.branch_head().unwrap()));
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
    let (nested, c, d) = run(
        &s,
        SplitInsertPair {
            parent: children[0].id(),
            role: Role::Side as u16,
            left_area: 5,
            left_index: 17,
            right_area: 4,
            right_index: 42,
        },
    )
    .unwrap();
    let second = s.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    let before = s.pin().unwrap().commit();
    assert!(
        matches!(branches.cherry_pick(second), Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS")
    );
    assert!(
        matches!(branches.review(worth_query_host::ReviewTarget::CherryPick(second)), Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS")
    );
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), before);
    assert_eq!(pin.name_of(root.id()).unwrap(), Some(parent));
    assert!(!pin.exists(c).unwrap());
    assert!(pin.verify_name(nested[0].id().to_bytes()).is_err());
    branches.cherry_pick(first).unwrap();
    let shown = branches
        .review(worth_query_host::ReviewTarget::CherryPick(second))
        .unwrap();
    let name = shown
        .with_candidate(|v| worth_query_host::SnapshotRead::name_of(v, d.id()))
        .unwrap();
    assert_eq!(name, Some(nested[1]));
    shown.commit(None, None).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(a.id()).unwrap(), None);
    assert_eq!(pin.name_of(d.id()).unwrap(), Some(nested[1]));
    branches.revert_commit(pin.commit()).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(children[0]));
    assert_eq!(pin.name_of(b.id()).unwrap(), Some(children[1]));
    assert!(pin.verify_name(nested[1].id().to_bytes()).is_err());
}

mod births;
mod retirement;
