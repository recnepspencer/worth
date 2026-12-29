//! Typed entity splits through declared actions and disclosed snapshots.

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy, WorthAction,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthSchema,
};
use worth_query_host::{
    Acted, Draft, EntityName, Error, GrantTarget, Home, NameInput, NameSelection, NamingBatch,
    RamDisk, RamMedia, ResolvedName, Run, ScopeKey, Session, SplitPosture, MAIN,
};

mod confined;
mod identity;
mod movements;

use super::fixture::{config, grant, principal, EDITOR, OWNER, VIEWER};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "lot.roles")]
#[repr(u16)]
pub enum Role {
    Side = 7,
    End = 8,
    Label = 9,
    Whole = 10,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "lot.ordinal", version = 3, role = Role)]
pub struct Ordinal {
    index: u128,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "lot.text", role = Role)]
pub struct Label {
    bytes: InlineBytes<4096>,
}

#[derive(WorthSchema)]
#[worth(entity = "lot.parcel")]
pub struct Parcel {
    pub area: i64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "lot.names", version = 2, entity = Parcel, role = Role,
        split(Side = Ordinal, End = Ordinal, Label = Label))]
pub struct Names;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lot.other", entity = Parcel, role = Role, split(Side = Ordinal))]
pub struct Other;

#[derive(WorthAction)]
#[worth(action = "lot.edit", writes(Parcel))]
pub struct Edit {}

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "lot.locate", evaluation = fresh, output = u64, reads(Parcel))]
pub struct Locate;

worth_program! {
    pub struct Lots;
    name: "lot.plan", entities: [Parcel], actions: [Edit], producers: [Locate], naming: [Names, Other],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Lots> {
    Home::open(RamMedia::new(disk), config()).unwrap().0
}

fn edit<T>(
    s: &Session<Lots>,
    f: impl FnMut(&mut Draft<'_, Lots, Edit>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

type Row = EntityRef<Parcel>;
fn setup(home: &Home<Lots>) -> (Session<Lots>, EntityName, [Row; 3]) {
    let s = home.session(principal(home, "editor", OWNER)).unwrap();
    let (parent, rows) = edit(&s, |w| {
        let root = w.insert(Parcel { area: 20 })?;
        let (parent, _) = w.name_entity(root, "lot.names", b"original")?;
        Ok((
            parent,
            [
                root,
                w.insert(Parcel { area: 9 })?,
                w.insert(Parcel { area: 11 })?,
            ],
        ))
    })
    .unwrap();
    (s, parent, rows)
}

fn ordinal(index: u128) -> Ordinal {
    Ordinal { index }
}
const HIGH: u128 = (1 << 96) + 1;

fn split(s: &Session<Lots>, parent: EntityName, a: Row, b: Row, reverse: bool) -> Vec<EntityName> {
    edit(s, |w| {
        let mut parts = [(ordinal(1), a), (ordinal(HIGH), b)];
        if reverse {
            parts.reverse();
        }
        w.split_entity::<Names, _>(parent, Role::Side, &parts)
    })
    .unwrap()
}

#[test]
fn canonical_sides_survive_a_divergent_merge_checkpoint_and_reopen() {
    let disk = RamDisk::new();
    let (editor, parent, a, b, children) = {
        let home = open(&disk);
        let (s, parent, [root, a, b]) = setup(&home);
        let fork = s.branches().create("reverse").unwrap();
        s.branches().switch(fork).unwrap();
        let reversed = split(&s, parent, a, b, true);
        s.branches().switch(MAIN).unwrap();
        edit(&s, |w| w.set(root, Parcel::AREA, 21)).unwrap();
        let children = split(&s, parent, a, b, false);
        assert_eq!(children, [reversed[1], reversed[0]]);
        assert_ne!(children[0], children[1]);
        let branches = s.branches();
        let review = branches.preview_merge(fork, None).unwrap();
        assert!(!review.fast_forward());
        branches.merge_branch(fork, None, None, None).unwrap();
        assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), None);
        home.checkpoint().unwrap();
        (s.principal(), parent, a, b, children)
    };
    disk.crash();
    let home = open(&disk);
    let s = home.session(editor).unwrap();
    let pin = s.pin().unwrap();
    let mut ordered = [(children[0], a.id()), (children[1], b.id())];
    ordered.sort();
    let candidates = ordered.map(|(_, id)| id).to_vec();
    assert_eq!(
        pin.resolve_name(parent, NameSelection::Exact).unwrap(),
        ResolvedName::Ambiguous {
            candidates: candidates.clone()
        }
    );
    assert_eq!(
        pin.resolve_name(parent, NameSelection::AllDescendants)
            .unwrap(),
        ResolvedName::Plural(candidates)
    );
    for (n, row, child) in [(1, a, children[0]), (HIGH, b, children[1])] {
        assert_eq!(pin.name_of(row.id()).unwrap(), Some(child));
        assert_eq!(pin.verify_name(child.id().to_bytes()).unwrap(), child);
        assert_eq!(
            pin.resolve_side::<Names, _>(parent, Role::Side, &ordinal(n))
                .unwrap(),
            ResolvedName::Exact(row.id())
        );
    }
    assert!(matches!(
        pin.resolve_side::<Names, _>(parent, Role::End, &ordinal(1))
            .unwrap(),
        ResolvedName::Ambiguous { .. }
    ));
    assert!(pin
        .resolve_side::<Other, _>(parent, Role::Side, &ordinal(1))
        .is_err());
}

#[test]
fn nested_splits_and_retirement_rewind_with_their_holders() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let children = split(&s, parent, a, b, false);
    s.history().undo(&s.expected_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    assert!(s
        .pin()
        .unwrap()
        .verify_name(children[0].id().to_bytes())
        .is_err());
    s.history().redo(&s.expected_head().unwrap()).unwrap();
    let (c, d) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 5 })?;
        let d = w.insert(Parcel { area: 4 })?;
        w.split_entity::<Names, _>(children[0], Role::End, &[(ordinal(1), c), (ordinal(2), d)])?;
        Ok((c, d))
    })
    .unwrap();
    let pin = s.pin().unwrap();
    let ResolvedName::Plural(mut all) = pin
        .resolve_name(parent, NameSelection::AllDescendants)
        .unwrap()
    else {
        panic!("three live leaves")
    };
    all.sort();
    let mut expected = [b.id(), c.id(), d.id()];
    expected.sort();
    assert_eq!(all, expected);
    edit(&s, |w| {
        w.delete(c)?;
        w.delete(d)
    })
    .unwrap();
    assert!(matches!(
        s.pin()
            .unwrap()
            .resolve_name(children[0], NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(b.id())
    );
    s.history().undo(&s.expected_head().unwrap()).unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_side::<Names, _>(children[0], Role::End, &ordinal(1))
            .unwrap(),
        ResolvedName::Exact(c.id())
    );
}

fn label(size: usize) -> Label {
    Label {
        bytes: InlineBytes::new(vec![5; size]).unwrap(),
    }
}

#[test]
fn caught_refusals_leave_no_partial_birth_or_holder_release() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    edit(&s, |w| {
        let busy = w.insert(Parcel { area: 3 })?;
        w.name_entity(busy, "lot.names", b"occupied")?;
        let gone = w.insert(Parcel { area: 1 })?;
        w.delete(gone)?;
        for (idx, second) in [(1, b), (2, a), (2, root), (2, busy), (2, gone)] {
            assert!(w
                .split_entity::<Names, _>(
                    parent,
                    Role::Side,
                    &[(ordinal(1), a), (ordinal(idx), second)]
                )
                .is_err());
        }
        let parts = [(ordinal(1), a), (ordinal(2), b)];
        assert!(w
            .split_entity::<Names, Ordinal>(parent, Role::Side, &[])
            .is_err());
        assert!(w
            .split_entity::<Names, _>(parent, Role::Side, &parts[..1])
            .is_err());
        assert!(w
            .split_entity::<Other, _>(parent, Role::Side, &parts)
            .is_err());
        for role in [Role::Whole, Role::Label] {
            assert!(w.split_entity::<Names, _>(parent, role, &parts).is_err());
        }
        assert!(w
            .split_entity::<Names, _>(parent, Role::Label, &[(label(1), a), (label(4085), b)])
            .is_err());
        let mut batch = NamingBatch::new();
        batch.split(
            NameInput::Existing(parent),
            SplitPosture::MintNew,
            &[(1, a.id()), (2, b.id())],
        );
        assert!(w.rename(&batch).is_err());
        let mut batch = NamingBatch::new();
        batch.preserve(NameInput::Existing(parent), a.id());
        assert!(w.rename(&batch).is_err());
        Ok(())
    })
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(root.id()).unwrap(), Some(parent));
    for row in [a, b] {
        assert_eq!(pin.name_of(row.id()).unwrap(), None);
    }
    edit(&s, |w| {
        w.split_entity::<Names, _>(parent, Role::Label, &[(label(1), a), (label(4084), b)])?;
        assert!(w.name_entity(root, "lot.names", b"original").is_err());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_side::<Names, _>(parent, Role::Label, &label(4084))
            .unwrap(),
        ResolvedName::Exact(b.id())
    );
}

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
    let (hidden, row) = edit(&s, |w| {
        w.in_scope(secret);
        let row = w.insert(Parcel { area: 7 })?;
        let other = w.insert(Parcel { area: 8 })?;
        Ok((w.name_entity(other, "lot.names", b"hidden")?.0, row))
    })
    .unwrap();
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    grant(
        &home,
        ("peer fork", peer.principal()),
        EDITOR,
        GrantTarget::Branch(fork),
    );
    let attempt = |who: &Session<Lots>, name, second| {
        edit(who, |w| {
            w.split_entity::<Names, _>(name, Role::Side, &[(ordinal(1), a), (ordinal(2), second)])
        })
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
    let refusal = edit(&other, |w| {
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), b)])
    })
    .unwrap_err();
    assert!(matches!(refusal, Error::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == parent.id())));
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
    use super::fixture::datums::{self, Model, Picks};
    use super::lean_vectors::{definition, numbers};
    use worth_query_decl::{FieldType, NameStanding, Value};
    let lean = include_str!("../../../../proofs/lean/relational/PersistentNaming.lean");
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
        s.history().undo(&s.expected_head().unwrap()).unwrap();
        check(&s);
        s.history().redo(&s.expected_head().unwrap()).unwrap();
        check(&s);
        s.branches().revert_commit(split_commit).unwrap();
        check(&s);
        drawing.split(&s);
        s.branches().switch(other).unwrap();
        datums::edit(&s, |d| d.set(drawing.model, Model::REVISION, 7)).unwrap();
        let (target, source) = if reverse {
            (drawing.branch, other)
        } else {
            (other, drawing.branch)
        };
        s.branches().switch(target).unwrap();
        s.branches().merge_branch(source, None, None, None).unwrap();
        check(&s);
        home.checkpoint().unwrap();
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
