//! Typed entity splits through declared actions and disclosed snapshots.

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy, ScopeKey, WorthAction,
    WorthEntity, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{
    Acted, Draft, EntityName, Error, GrantTarget, Home, NameSelection, ResolvedName, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia, SplitPosture};
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{NameInput, NamingBatch};
use worth_query_ops::{OpsConflictReviewExt, OpsDraftAdvancedExt, OpsReadExt};

mod confined;
mod identity;
mod movements;

use confined::{Locate, Shown, Unread};

use super::fixture::{config, grant, principal, EDITOR, OWNER, VIEWER};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "lot.roles")]
#[repr(u16)]
pub enum Role {
    Side = 7,
    End = 8,
    Label = 9,
    Whole = 10,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lot.ordinal", version = 3, role = Role)]
pub struct Ordinal {
    index: u128,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lot.text", role = Role)]
pub struct Label {
    bytes: InlineBytes<4096>,
}

#[derive(WorthEntity)]
#[worth(name = "lot.parcel")]
pub struct Parcel {
    pub area: i64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "lot.names", version = 2, entity = Parcel, role = Role,
        split(Side = Ordinal, End = Ordinal, Label = Label))]
pub struct Names;

#[derive(WorthNamingScheme)]
#[worth(name = "lot.other", entity = Parcel, role = Role, split(Side = Ordinal))]
pub struct Other;

#[derive(WorthAction)]
#[worth(name = "lot.edit", writes(Parcel))]
pub struct Edit {}

worth_program! {
    pub struct Lots;
    name: "lot.plan", entities: [Parcel], actions: [Edit], recipes: [Locate, Shown, Unread], naming: [Names, Other],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Lots> {
    confined::locating(worth_query_open::HomeBuilder::<Lots>::new(
        RamMedia::new(disk),
        config(),
    ))
}

fn edit<T>(
    s: &Session<Lots>,
    mut f: impl FnMut(&mut Draft<'_, Lots, Edit>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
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
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        assert!(!review.fast_forward());
        branches.merge_branch(fork, None, None).unwrap();
        assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), None);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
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
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().name_of(root.id()).unwrap(), Some(parent));
    assert!(s
        .pin()
        .unwrap()
        .verify_name(children[0].id().to_bytes())
        .is_err());
    s.history().redo(&s.branch_head().unwrap()).unwrap();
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
    s.history().undo(&s.branch_head().unwrap()).unwrap();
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

mod parent_identity;
