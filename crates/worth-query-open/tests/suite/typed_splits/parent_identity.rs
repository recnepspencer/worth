use super::*;

#[test]
fn hidden_and_missing_parents_and_holders_refuse_alike() {
    let home = open(&RamDisk::new());
    let (s, parent, [_root, a, b]) = setup(&home);
    let other = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let secret = ScopeKey::__from_raw_storage(3);
    grant(
        &home,
        ("secret", s.principal()),
        EDITOR,
        GrantTarget::Scope(secret),
    );
    let fork = s.branches().create("private").unwrap();
    s.branches().switch(fork).unwrap();
    let (hidden, row) = run(&s, InsertHiddenNamed { scope: secret }).unwrap();
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    grant(
        &home,
        ("peer fork", peer.principal()),
        EDITOR,
        GrantTarget::Branch(fork),
    );
    let attempt = |who: &Session<Lots>, name: EntityName, second| {
        run(
            who,
            SplitOrdinal {
                parent: name.id(),
                role: Role::Side as u16,
                left_index: 1,
                left: a,
                right_index: 2,
                right: second,
            },
        )
        .unwrap_err()
        .to_string()
    };
    let read = || {
        peer.pin()
            .unwrap()
            .resolve_side::<Names, _>(hidden, Role::Side, &ordinal(1))
            .unwrap_err()
            .to_string()
    };
    let absent = read();
    let missing = (attempt(&peer, hidden, b), attempt(&peer, parent, row));
    peer.branches().switch(fork).unwrap();
    assert_eq!(absent, read());
    assert_eq!(
        missing,
        (attempt(&peer, hidden, b), attempt(&peer, parent, row))
    );
    let refusal = run(
        &other,
        SplitOrdinal {
            parent: parent.id(),
            role: Role::Side as u16,
            left_index: 1,
            left: a,
            right_index: 2,
            right: b,
        },
    )
    .unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_into_inner(refusal), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == parent.id()))
    );
    grant(
        &home,
        ("read only", peer.principal()),
        VIEWER,
        GrantTarget::Scope(secret),
    );
    assert!(peer.pin().unwrap().exists(row).unwrap());
    assert_eq!(attempt(&peer, parent, row), missing.1);
    let hidden_reader = home.session(principal(&home, "public", EDITOR)).unwrap();
    grant(
        &home,
        ("public fork", hidden_reader.principal()),
        EDITOR,
        GrantTarget::Branch(fork),
    );
    hidden_reader.branches().switch(fork).unwrap();
    split(&s, parent, a, row, false);
    let pin = hidden_reader.pin().unwrap();
    let singleton = ResolvedName::Ambiguous {
        candidates: vec![a.id()],
    };
    assert_eq!(
        pin.resolve_name(parent, NameSelection::Exact).unwrap(),
        singleton
    );
    for n in [HIGH, 55] {
        assert_eq!(
            pin.resolve_side::<Names, _>(parent, Role::Side, &ordinal(n))
                .unwrap(),
            singleton
        );
    }
    assert_eq!(pin.name_of(row.id()).unwrap(), None);
}

#[test]
fn stored_standing_matches_cold_resolution_across_history_and_both_merge_directions() {
    use super::super::fixture::datums::{self, Picks};
    use super::super::lean_vectors::{definition, numbers};
    use worth_query_decl::lowering::{FieldType, Value};
    use worth_query_decl::NameStanding;
    let lean = include_str!("../../../../../proofs/lean/relational/PersistentNaming.lean");
    let expected: Vec<_> = numbers(definition(lean, "standingHistoryVector"))
        .into_iter()
        .map(Value::UInt)
        .collect();
    for reverse in [false, true] {
        let disk = RamDisk::new();
        let home = datums::open(&disk);
        let (s, drawing) = datums::drawing(&home);
        let mut history = Vec::new();
        let mut check = |s: &Session<Picks>| {
            let cold = match s
                .pin()
                .unwrap()
                .resolve_name(drawing.parent, NameSelection::Exact)
                .unwrap()
            {
                ResolvedName::Exact(_) => NameStanding::Live,
                ResolvedName::Ambiguous { .. } => NameStanding::Choose,
                ResolvedName::Retired { .. } => NameStanding::Retired,
                ResolvedName::Plural(_) => panic!("an exact lookup returned a plural answer"),
            };
            let stored = drawing.state(s);
            assert_eq!(stored, cold);
            history.push(stored.to_value().unwrap());
        };
        let other = s.branches().create("other").unwrap();
        drawing.split(&s);
        let split_commit = s.pin().unwrap().commit();
        check(&s);
        s.history().undo(&s.branch_head().unwrap()).unwrap();
        check(&s);
        s.history().redo(&s.branch_head().unwrap()).unwrap();
        check(&s);
        s.branches().revert_commit(split_commit).unwrap();
        check(&s);
        drawing.split(&s);
        s.branches().switch(other).unwrap();
        datums::edit(
            &s,
            datums::SetModelRevision {
                model: drawing.model,
                revision: 7,
            },
        )
        .unwrap();
        let (target, source) = if reverse {
            (drawing.branch, other)
        } else {
            (other, drawing.branch)
        };
        s.branches().switch(target).unwrap();
        s.branches().merge_branch(source, None, None).unwrap();
        check(&s);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let who = s.principal();
        drop((s, home));
        disk.crash();
        let home = datums::open(&disk);
        let s = home.session(who).unwrap();
        s.branches().switch(target).unwrap();
        check(&s);
        assert_eq!(history, expected);
    }
}
