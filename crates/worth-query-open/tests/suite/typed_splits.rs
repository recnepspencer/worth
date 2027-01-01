//! Typed entity splits through declared actions and disclosed snapshots.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_decl::lowering::{Action, Declares, Latest, PersistentNameId, WorthAction};
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, worth_program, BoundedString, BranchAuthorization,
    EntityId, EntityRef, InlineBytes, RebacPolicy, ScopeKey, WorthEntity,
};
use worth_query_host::{
    Draft, EntityName, Error, GrantTarget, Home, InstalledAction, NameSelection, ResolvedName,
    Session, MAIN,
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

#[derive(Clone, Default)]
pub struct LotsHook {
    attempts: Arc<AtomicUsize>,
    intervene: Arc<Mutex<Option<Intervene>>>,
}

enum Intervene {
    SetArea {
        home: Home<Lots>,
        who: EntityId,
        row: Row,
        area: i64,
    },
    Insert {
        home: Home<Lots>,
        who: EntityId,
        area: i64,
    },
}

impl LotsHook {
    pub(super) fn attempts(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }

    pub(super) fn set_area_once(&self, home: Home<Lots>, who: EntityId, row: Row, area: i64) {
        *self.intervene.lock().unwrap() = Some(Intervene::SetArea {
            home,
            who,
            row,
            area,
        });
    }

    pub(super) fn insert_once(&self, home: Home<Lots>, who: EntityId, area: i64) {
        *self.intervene.lock().unwrap() = Some(Intervene::Insert { home, who, area });
    }
}

fn decode_role(role: u16) -> Role {
    match role {
        7 => Role::Side,
        8 => Role::End,
        9 => Role::Label,
        _ => Role::Whole,
    }
}

pub(super) fn text<const N: usize>(s: &str) -> BoundedString<N> {
    BoundedString::new(s).unwrap()
}

#[worth_query_host::action(ephemeral, name = "lot.setup_parcels", writes(Parcel))]
pub fn setup_parcels(
    w: &mut Draft<'_, Lots, SetupParcels>,
) -> Result<(EntityName, [Row; 3]), Error> {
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
}

#[worth_query_host::action(name = "lot.insert_parcel", writes(Parcel))]
pub fn insert_parcel(
    w: &mut Draft<'_, Lots, InsertParcel>,
    scope: Option<ScopeKey>,
    area: i64,
) -> Result<Row, Error> {
    if let Some(scope) = scope {
        w.in_scope(scope).insert(Parcel { area })
    } else {
        w.insert(Parcel { area })
    }
}

#[worth_query_host::action(name = "lot.insert_pair", writes(Parcel))]
pub fn insert_pair(
    w: &mut Draft<'_, Lots, InsertPair>,
    scope: Option<ScopeKey>,
    a: i64,
    b: i64,
) -> Result<(Row, Row), Error> {
    if let Some(scope) = scope {
        w.in_scope(scope);
    }
    Ok((w.insert(Parcel { area: a })?, w.insert(Parcel { area: b })?))
}

#[worth_query_host::action(ephemeral, name = "lot.insert_eight", writes(Parcel))]
pub fn insert_eight(w: &mut Draft<'_, Lots, InsertEight>, area: i64) -> Result<[Row; 8], Error> {
    let mut row = || w.insert(Parcel { area });
    Ok([
        row()?,
        row()?,
        row()?,
        row()?,
        row()?,
        row()?,
        row()?,
        row()?,
    ])
}

#[worth_query_host::action(name = "lot.set_area", writes(Parcel::AREA))]
pub fn set_area(w: &mut Draft<'_, Lots, SetArea>, parcel: Row, area: i64) -> Result<(), Error> {
    w.set(parcel, Parcel::AREA, area)
}

#[worth_query_host::action(name = "lot.delete_parcels", writes(Parcel))]
pub fn delete_parcels(
    w: &mut Draft<'_, Lots, DeleteParcels>,
    parcels: worth_query_decl::BoundedVec<Row, 4096>,
) -> Result<(), Error> {
    for parcel in parcels.as_slice().iter().cloned() {
        w.delete(parcel)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "lot.move_scopes", writes(Parcel))]
pub fn move_scopes(
    w: &mut Draft<'_, Lots, MoveScopes>,
    parcels: worth_query_decl::BoundedVec<Row, 4096>,
    scope: ScopeKey,
) -> Result<(), Error> {
    for parcel in parcels.as_slice().iter().cloned() {
        w.move_scope(parcel, scope)?;
    }
    Ok(())
}

#[worth_query_host::action(ephemeral, name = "lot.name_parcel", writes(Parcel))]
pub fn name_parcel(
    w: &mut Draft<'_, Lots, NameParcel>,
    parcel: Row,
    scheme: BoundedString<32>,
    key: BoundedString<64>,
) -> Result<EntityName, Error> {
    let scheme: &'static str = match scheme.as_str() {
        "lot.names" => "lot.names",
        "lot.other" => "lot.other",
        other => panic!("unexpected scheme {other}"),
    };
    Ok(w.name_entity(parcel, scheme, key.as_str().as_bytes())?.0)
}

#[worth_query_host::action(ephemeral, name = "lot.insert_hidden_named", writes(Parcel))]
pub fn insert_hidden_named(
    w: &mut Draft<'_, Lots, InsertHiddenNamed>,
    scope: ScopeKey,
) -> Result<(EntityName, Row), Error> {
    w.in_scope(scope);
    let row = w.insert(Parcel { area: 7 })?;
    let other = w.insert(Parcel { area: 8 })?;
    Ok((w.name_entity(other, "lot.names", b"hidden")?.0, row))
}

#[worth_query_host::action(ephemeral, name = "lot.split_ordinal", writes(Parcel))]
pub fn split_ordinal(
    w: &mut Draft<'_, Lots, SplitOrdinal>,
    parent: PersistentNameId,
    role: u16,
    left_index: u128,
    left: Row,
    right_index: u128,
    right: Row,
) -> Result<Vec<EntityName>, Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    w.split_entity::<Names, _>(
        parent,
        decode_role(role),
        &[(ordinal(left_index), left), (ordinal(right_index), right)],
    )
}

#[worth_query_host::action(ephemeral, name = "lot.split_insert_pair", writes(Parcel))]
pub fn split_insert_pair(
    w: &mut Draft<'_, Lots, SplitInsertPair>,
    parent: PersistentNameId,
    role: u16,
    left_area: i64,
    left_index: u128,
    right_area: i64,
    right_index: u128,
) -> Result<(Vec<EntityName>, Row, Row), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    let c = w.insert(Parcel { area: left_area })?;
    let d = w.insert(Parcel { area: right_area })?;
    let names = w.split_entity::<Names, _>(
        parent,
        decode_role(role),
        &[(ordinal(left_index), c), (ordinal(right_index), d)],
    )?;
    Ok((names, c, d))
}

#[worth_query_host::action(name = "lot.split_sides", writes(Parcel))]
pub fn split_sides(
    w: &mut Draft<'_, Lots, SplitSides>,
    parent: PersistentNameId,
    left: Row,
    right: Row,
) -> Result<(), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    w.split_entity::<Names, _>(
        parent,
        Role::Side,
        &[(ordinal(1), left), (ordinal(2), right)],
    )?;
    Ok(())
}

#[worth_query_host::action(name = "lot.split_and_move", writes(Parcel))]
pub fn split_and_move(
    w: &mut Draft<'_, Lots, SplitAndMove>,
    parent: PersistentNameId,
    plain: Row,
    other: Row,
    scope: ScopeKey,
) -> Result<(), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    let parts = [(ordinal(1), plain), (ordinal(2), other)];
    w.split_entity::<Names, _>(parent, Role::Side, &parts)?;
    w.move_scope(plain, scope)
}

#[worth_query_host::action(ephemeral, name = "lot.split_insert_one", writes(Parcel))]
pub fn split_insert_one(
    w: &mut Draft<'_, Lots, SplitInsertOne>,
    parent: PersistentNameId,
    left_index: u128,
    left: Row,
    right_index: u128,
    right_area: i64,
) -> Result<(Vec<EntityName>, Row), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    let c = w.insert(Parcel { area: right_area })?;
    let names = w.split_entity::<Names, _>(
        parent,
        Role::Side,
        &[(ordinal(left_index), left), (ordinal(right_index), c)],
    )?;
    Ok((names, c))
}

#[worth_query_host::action(ephemeral, name = "lot.split_delete_hidden", writes(Parcel))]
pub fn split_delete_hidden(
    w: &mut Draft<'_, Lots, SplitDeleteHidden>,
    parent: PersistentNameId,
    a: Row,
    scope: ScopeKey,
) -> Result<EntityName, Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    let hidden = w.in_scope(scope).insert(Parcel { area: 7 })?;
    let children =
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), hidden)])?;
    w.delete(hidden)?;
    Ok(children[1])
}

#[worth_query_host::action(ephemeral, name = "lot.nested_grandchild", writes(Parcel))]
pub fn nested_grandchild(
    w: &mut Draft<'_, Lots, NestedGrandchild>,
    parent: PersistentNameId,
    a: Row,
    b: Row,
    c: Row,
    d_row: Row,
) -> Result<EntityName, Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    let child =
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), b)])?[0];
    Ok(w.split_entity::<Names, _>(child, Role::Side, &[(ordinal(3), c), (ordinal(4), d_row)])?[0])
}

#[worth_query_host::action(name = "lot.caught_refusals", writes(Parcel))]
pub fn caught_refusals(
    w: &mut Draft<'_, Lots, CaughtRefusals>,
    parent: PersistentNameId,
    root: Row,
    a: Row,
    b: Row,
) -> Result<(), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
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
    assert!(w.rename::<Parcel>(&batch).is_err());
    let mut batch = NamingBatch::new();
    batch.preserve(NameInput::Existing(parent), a.id());
    assert!(w.rename::<Parcel>(&batch).is_err());
    Ok(())
}

#[worth_query_host::action(name = "lot.split_label_and_retry_name", writes(Parcel))]
pub fn split_label_and_retry_name(
    w: &mut Draft<'_, Lots, SplitLabelAndRetryName>,
    parent: PersistentNameId,
    root: Row,
    a: Row,
    b: Row,
) -> Result<(), Error> {
    let parent = w.verify_name(parent.to_bytes())?;
    w.split_entity::<Names, _>(parent, Role::Label, &[(label(1), a), (label(4084), b)])?;
    assert!(w.name_entity(root, "lot.names", b"original").is_err());
    Ok(())
}

#[worth_query_host::action(name = "lot.split_with_intervene", writes(Parcel), with = LotsHook)]
pub fn split_with_intervene(
    w: &mut Draft<'_, Lots, SplitWithIntervene>,
    hook: &LotsHook,
    parent: PersistentNameId,
    left_index: u128,
    left: Row,
    right_index: u128,
    right: Row,
) -> Result<(), Error> {
    hook.attempts.fetch_add(1, Ordering::SeqCst);
    let parent = w.verify_name(parent.to_bytes())?;
    w.split_entity::<Names, _>(
        parent,
        Role::Side,
        &[(ordinal(left_index), left), (ordinal(right_index), right)],
    )?;
    if let Some(intervene) = hook.intervene.lock().unwrap().take() {
        match intervene {
            Intervene::SetArea {
                home,
                who,
                row,
                area,
            } => {
                let peer = home.session(who)?;
                run(&peer, SetArea { parcel: row, area })?;
            }
            Intervene::Insert { home, who, area } => {
                let peer = home.session(who)?;
                run(&peer, InsertParcel { scope: None, area })?;
            }
        }
    }
    Ok(())
}

worth_program! {
    pub struct Lots;
    name: "lot.plan",
    resources: [LotsHook],

    declare: [
        Parcel,
        SetupParcels,
        InsertParcel,
        InsertPair,
        InsertEight,
        SetArea,
        DeleteParcels,
        MoveScopes,
        NameParcel,
        InsertHiddenNamed,
        SplitOrdinal,
        SplitInsertPair,
        SplitAndMove, SplitSides,
        SplitInsertOne,
        SplitDeleteHidden,
        NestedGrandchild,
        CaughtRefusals,
        SplitLabelAndRetryName,
        SplitWithIntervene,
        Names,
        Other,
        Locate,
        Shown,
        Unread,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Lots> {
    open_with_hook(disk, LotsHook::default())
}

fn open_with_hook(disk: &RamDisk, hook: LotsHook) -> Home<Lots> {
    confined::locating(
        worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(disk), config()).provide(hook),
    )
}

fn run<A>(s: &Session<Lots>, input: A) -> Result<A::Made, Error>
where
    Lots: Declares<Action, A>,
    A: InstalledAction<Lots, Refusal = Error> + WorthAction<Basis = Latest>,
{
    s.act(input).map_err(worth_query_host::Error::from)
}

type Row = EntityRef<Parcel>;
fn setup(home: &Home<Lots>) -> (Session<Lots>, EntityName, [Row; 3]) {
    let s = home.session(principal(home, "editor", OWNER)).unwrap();
    let (parent, rows) = s.act_ephemeral(SetupParcels {}).unwrap();
    (s, parent, rows)
}

fn ordinal(index: u128) -> Ordinal {
    Ordinal { index }
}
const HIGH: u128 = (1 << 96) + 1;

fn split(s: &Session<Lots>, parent: EntityName, a: Row, b: Row, reverse: bool) -> Vec<EntityName> {
    let (left_index, left, right_index, right) = if reverse {
        (HIGH, b, 1, a)
    } else {
        (1, a, HIGH, b)
    };
    s.act_ephemeral(SplitOrdinal {
        parent: parent.id(),
        role: Role::Side as u16,
        left_index,
        left,
        right_index,
        right,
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
        run(
            &s,
            SetArea {
                parcel: root,
                area: 21,
            },
        )
        .unwrap();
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
    let (_, c, d) = s
        .act_ephemeral(SplitInsertPair {
            parent: children[0].id(),
            role: Role::End as u16,
            left_area: 5,
            left_index: 1,
            right_area: 4,
            right_index: 2,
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
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![c, d]).unwrap(),
        },
    )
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
    run(
        &s,
        CaughtRefusals {
            parent: parent.id(),
            root,
            a,
            b,
        },
    )
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(root.id()).unwrap(), Some(parent));
    for row in [a, b] {
        assert_eq!(pin.name_of(row.id()).unwrap(), None);
    }
    run(
        &s,
        SplitLabelAndRetryName {
            parent: parent.id(),
            root,
            a,
            b,
        },
    )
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
