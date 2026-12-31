use super::*;
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::lowering::{NoRefusal, PersistentNameId, WorthProducer};
use worth_query_decl::WorthBinaryValue;
use worth_query_host::{Confined, PinnedSnapshot};
use worth_query_open::HomeBuilder;
use worth_query_ops::CausalBudget;

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 3,
    max_nodes: 10,
};

/// What a recipe looks up about a name or its holder.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "lot.lookup")]
#[repr(u8)]
pub enum Lookup {
    /// How many live descendants the name has, or why it has none:
    /// [`UNKNOWN`] or [`RETIRED`].
    Descendants(PersistentNameId) = 1,
    /// The same, given up as unknown unless each side answers as it does
    /// for a reader who sees one of them.
    OneSide(PersistentNameId) = 2,
    /// The one holder's slot, or how many there are to choose from.
    Holder(PersistentNameId) = 3,
    /// One where the row has a name.
    Named(EntityRef<Parcel>) = 4,
    /// The area of a named row, found again through its name.
    AreaByName(EntityRef<Parcel>) = 5,
}

const UNKNOWN: u64 = 1_000;
const RETIRED: u64 = 1_001;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "lot.locate", question = Lookup, output = u64, reads(Parcel::AREA), memo = none)]
pub struct Locate;

/// The same lookup, whose answer is shown as the area of a parcel.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = on, name = "lot.shown_on")]
pub struct ShownOn {
    on: EntityRef<Parcel>,
    lookup: Lookup,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "lot.shown", question = ShownOn, publishes = Parcel::AREA, output = u64, reads(Parcel::AREA), memo = none)]
pub struct Shown;

/// One that declares no row to find holders among.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "lot.unread", question = Lookup, output = u64, uses(Locate))]
pub struct Unread;

fn look<W: WorthProducer<Refusal = NoRefusal>>(
    c: &Confined<'_, Lots, W>,
    asked: &Lookup,
) -> Result<u64, Error> {
    let descendants = |name: &PersistentNameId| {
        let found = c.resolve_stored_name(name.to_bytes(), NameSelection::AllDescendants);
        Ok(match found {
            Ok(ResolvedName::Exact(_)) => 1,
            Ok(ResolvedName::Plural(ids) | ResolvedName::Ambiguous { candidates: ids }) => {
                ids.len() as u64
            }
            Ok(ResolvedName::Retired { .. }) => RETIRED,
            Err(ref err) if matches!(worth_query_runtime::error_inner(err), worth_query_runtime::ErrorInner::Relational(e) if matches!(**e, worth_relational::Error::UnknownName(id) if id == *name)) => {
                UNKNOWN
            }
            Err(error) => return Err(error),
        })
    };
    match asked {
        Lookup::Descendants(name) => descendants(name),
        Lookup::OneSide(name) => {
            let side =
                c.resolve_stored_side::<Names, _>(name.to_bytes(), Role::Side, &ordinal(HIGH))?;
            match side {
                ResolvedName::Ambiguous { candidates } if candidates.len() == 1 => {
                    descendants(name)
                }
                ResolvedName::Exact(_)
                | ResolvedName::Plural(_)
                | ResolvedName::Retired { .. }
                | ResolvedName::Ambiguous { .. } => Ok(UNKNOWN),
            }
        }
        Lookup::Holder(name) => Ok(
            match c.resolve_stored_name(name.to_bytes(), NameSelection::Exact)? {
                ResolvedName::Exact(id) => id.slot(),
                ResolvedName::Plural(ids) | ResolvedName::Ambiguous { candidates: ids } => {
                    ids.len() as u64
                }
                ResolvedName::Retired { .. } => RETIRED,
            },
        ),
        Lookup::Named(row) => Ok(u64::from(c.name_of(row.id())?.is_some())),
        Lookup::AreaByName(row) => {
            let Some(name) = c.name_of(row.id())? else {
                return Ok(0);
            };
            assert_eq!(
                c.resolve_name(name, NameSelection::Exact)?,
                ResolvedName::Exact(row.id())
            );
            Ok(c.view(*row)?.area as u64)
        }
    }
}

pub(super) fn locating(home: HomeBuilder<Lots>) -> Home<Lots> {
    let home = home.bind_recipe::<Locate>(|c, asked| Ok(look(c, asked)?));
    let home = home.bind_recipe::<Shown>(|c, asked| Ok(look(c, &asked.lookup)?));
    let home = home.bind_recipe::<Unread>(|c, asked| Ok(look(c, asked)?));
    home.open().unwrap().0
}

fn inspect(pin: &PinnedSnapshot<Lots>, root: Row, shown: Row, hidden: Row) {
    let source = (shown.id(), Parcel::AREA.id());
    let out = (root.id(), Parcel::AREA.id());
    assert_eq!(
        pin.impact(shown, Parcel::AREA, BUDGET).unwrap().derived,
        [out]
    );
    assert!(pin
        .impact(hidden, Parcel::AREA, BUDGET)
        .unwrap()
        .derived
        .is_empty());
    let tree = pin
        .why_derived(root, Parcel::AREA, BUDGET)
        .unwrap()
        .unwrap();
    assert_eq!(tree.edges, [(out, source)]);
    assert!(!tree.truncated);
}

#[test]
fn withheld_successor_is_absent_from_results_and_persisted_causes_even_after_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, parent, [root, shown, hidden]) = setup(&home);
    let reader = principal(&home, "supplier", VIEWER);
    let secret = ScopeKey::__from_raw_storage(3);
    grant(
        &home,
        ("private", s.principal()),
        EDITOR,
        GrantTarget::Scope(secret),
    );
    run(
        &s,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![hidden]).unwrap(),
            scope: secret,
        },
    )
    .unwrap();
    let children = split(&s, parent, shown, hidden, false);
    let pin = home.session(reader).unwrap().pin().unwrap();
    // One holder to choose from, and it is the one descendant.
    let look = |lookup| pin.once::<Locate>(lookup);
    assert_eq!(look(Lookup::Holder(parent.id())).unwrap(), 1);
    assert_eq!(look(Lookup::Descendants(parent.id())).unwrap(), 1);
    let refusal = look(Lookup::Holder(children[1].id())).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_into_inner(refusal), worth_query_runtime::ErrorInner::Relational(e)
        if matches!(*e, worth_relational::Error::UnknownName(id) if id == children[1].id()))
    );
    assert_eq!(look(Lookup::Named(hidden)).unwrap(), 0);
    assert_eq!(look(Lookup::Named(shown)).unwrap(), 1);

    let asked = ShownOn {
        on: root,
        lookup: Lookup::Descendants(parent.id()),
    };
    assert_eq!(home.save::<Shown>(&pin, asked.clone()).unwrap(), 1);
    inspect(&pin, root, shown, hidden);
    let owner = s.principal();
    drop((pin, s));
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let kept = runs::<_, Shown, _>(&home, &pin, || {
        inspect(&pin, root, shown, hidden);
        home.save::<Shown>(&pin, asked.clone()).unwrap()
    });
    assert_eq!(kept, (1, 0));

    // Disclosure changes without a naming write. The old causal edge
    // must expire before a replacement answer is computed.
    let editor = home.session(owner).unwrap();
    run(
        &editor,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![hidden]).unwrap(),
            scope: ScopeKey::DEFAULT,
        },
    )
    .unwrap();
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert!(pin
        .impact(shown, Parcel::AREA, BUDGET)
        .unwrap()
        .derived
        .is_empty());
    assert_eq!(home.save::<Shown>(&pin, asked).unwrap(), 2);
}

#[test]
fn a_recipe_resolves_names_only_to_rows_it_declares() {
    let home = open(&RamDisk::new());
    let (s, name, [root, ..]) = setup(&home);
    let pin = s.pin().unwrap();
    for lookup in [
        Lookup::Holder(name.id()),
        Lookup::Descendants(name.id()),
        Lookup::OneSide(name.id()),
        Lookup::Named(root),
    ] {
        let refused = pin.once::<Unread>(lookup);
        assert!(matches!(refused, Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"));
    }
}

#[test]
fn a_cached_absent_holder_lookup_observes_a_birth_without_a_row_edit() {
    let home = open(&RamDisk::new());
    let (s, _, [_, row, _]) = setup(&home);
    let lookup = || s.pin().unwrap().once::<Locate>(Lookup::Named(row)).unwrap();
    assert_eq!(lookup(), 0);
    run(
        &s,
        NameParcel {
            parcel: row,
            scheme: text("lot.names"),
            key: text("new"),
        },
    )
    .unwrap();
    assert_eq!(lookup(), 1);
}

#[test]
fn withheld_sibling_edits_preserve_supplier_name_memo_and_causality() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, shown, hidden]) = setup(&home);
    let supplier = home.session(principal(&home, "supplier", VIEWER)).unwrap();
    let a = ScopeKey::__from_raw_storage(3);
    let b = ScopeKey::__from_raw_storage(4);
    for (label, scope) in [("first", a), ("second", b)] {
        grant(
            &home,
            (label, s.principal()),
            EDITOR,
            GrantTarget::Scope(scope),
        );
    }
    run(
        &s,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![hidden]).unwrap(),
            scope: a,
        },
    )
    .unwrap();
    let children = split(&s, parent, shown, hidden, false);
    let asked = ShownOn {
        on: root,
        lookup: Lookup::OneSide(parent.id()),
    };
    // A resident-only answer cannot fall back to a durable one.
    let resident = Lookup::Descendants(parent.id());
    let observe = || {
        let pin = supplier.pin().unwrap();
        let resident = || pin.once::<Locate>(resident.clone()).unwrap();
        let resident = runs::<_, Locate, _>(&home, &pin, resident);
        let impact = pin.impact(shown, Parcel::AREA, BUDGET).unwrap();
        let why = pin.why_derived(root, Parcel::AREA, BUDGET).unwrap();
        let answer = || home.save::<Shown>(&pin, asked.clone()).unwrap();
        let answer = runs::<_, Shown, _>(&home, &pin, answer);
        (resident, answer, impact, why)
    };
    let first = observe();
    assert_eq!((first.0, first.1), ((1, 1), (1, 1)));
    let baseline = observe();
    assert_eq!((baseline.0, baseline.1), ((1, 0), (1, 0)));
    inspect(&supplier.pin().unwrap(), root, shown, hidden);
    run(
        &s,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![hidden]).unwrap(),
            scope: b,
        },
    )
    .unwrap();
    let moved = observe();
    let (x, y) = run(
        &s,
        InsertPair {
            scope: Some(b),
            a: 5,
            b: 6,
        },
    )
    .unwrap();
    split(&s, children[1], x, y, false);
    let divided = observe();
    assert_eq!([moved, divided], [baseline.clone(), baseline]);
}

#[test]
fn a_negative_stored_lookup_survives_private_split_retirement_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, name, [root, a, b]) = setup(&home);
    let reader = principal(&home, "supplier", VIEWER);
    let secret = ScopeKey::__from_raw_storage(3);
    grant(
        &home,
        ("private", s.principal()),
        EDITOR,
        GrantTarget::Scope(secret),
    );
    run(
        &s,
        MoveScopes {
            parcels: worth_query_decl::BoundedVec::new(vec![root, a, b]).unwrap(),
            scope: secret,
        },
    )
    .unwrap();
    let asked = Lookup::Descendants(name.id());
    let looked = |home: &Home<Lots>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        let save = || home.save::<Locate>(&pin, asked.clone()).unwrap();
        runs::<_, Locate, _>(home, &pin, save)
    };
    assert_eq!(looked(&home), (UNKNOWN, 1));
    split(&s, name, a, b, false);
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a, b]).unwrap(),
        },
    )
    .unwrap();
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    assert_eq!(looked(&home), (UNKNOWN, 0), "a private change woke it");
    grant(
        &home,
        ("disclose", reader),
        VIEWER,
        GrantTarget::Scope(secret),
    );
    assert_eq!(looked(&home), (RETIRED, 1));
}

#[test]
fn live_frames_name_birth_wakes_a_cached_absence() {
    use crate::suite::live_frames::{install, offered, vector};
    let home = open(&RamDisk::new());
    let (s, _, [_, row, _]) = setup(&home);
    let mut d = s.live_display().unwrap();
    let lookup = |pin: &PinnedSnapshot<Lots>| pin.once::<Locate>(Lookup::AreaByName(row)).unwrap();
    install(&mut d);
    let supplier = home
        .session(crate::suite::fixture::entrant(&home, "supplier"))
        .unwrap();
    let mut hidden = supplier.live_display().unwrap();
    install(&mut hidden);
    let before = lookup(d.shown().unwrap().pin());
    run(
        &s,
        NameParcel {
            parcel: row,
            scheme: text("lot.names"),
            key: text("new"),
        },
    )
    .unwrap();
    assert!(matches!(
        hidden.poll().unwrap(),
        worth_query_host::DisplayFrame::Quiet
    ));
    assert_eq!(
        [before, lookup(offered(&mut d).shown().pin())].as_slice(),
        vector("namesVector")
    );
}
