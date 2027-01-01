//! The Lean models' conformance vectors, replayed against production.
//!
//! Each Lean file proves its theorems about a model and proves the model
//! produces a recorded vector; these tests parse the same vector out of the
//! Lean source and require the production home to produce it too.

mod groups;

use std::collections::BTreeMap;

use worth_authz::Ability;
use worth_home::{CommitOutcome, ForkNote, Home};
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{
    ConflictReason, DurabilityPolicy, Error, MergePosture, NameInput, NameSpec, NamingBatch,
    OfEntity, ReadView, SplitPosture, MAIN,
};
use worth_value::{PersistentNameId, Value};

use super::fixture::{admit, home, principal, text, NAMES, NODE, NOTE, READINGS, SCOPE};

const FENCE: &str = include_str!("../../../../proofs/lean/relational/CommitExactness.lean");
const NAMING: &str = include_str!("../../../../proofs/lean/relational/PersistentNaming.lean");
const BUNDLE: &str = include_str!("../../../../proofs/lean/relational/EntityBundle.lean");

pub(super) fn live_vector(name: &str) -> Vec<u64> {
    lean_vector(
        include_str!("../../../../proofs/lean/live_footprint/LiveFootprint.lean"),
        name,
    )
}

/// The numbers of the array the Lean file defines as `name`.
pub(super) fn lean_vector<N: std::str::FromStr>(lean: &str, name: &str) -> Vec<N>
where
    N::Err: std::fmt::Debug,
{
    let start = lean
        .find(&format!("def {name} "))
        .expect("the Lean file defines the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

/// Puts `key` (`cluster * 100 + slot`) at a new version: changes its row,
/// or inserts it. (A write of the value already there is no write at all.)
fn put(home: &Home, keys: &mut BTreeMap<u64, EntityId>, key: u64) {
    let known = keys.get(&key).copied();
    let version = format!("{key}@{}", home.branch(MAIN).unwrap().head());
    let entity = home
        .act(MAIN, |tx| {
            let entity = match known {
                Some(entity) => entity,
                None => tx.create(NODE, key / 100, SCOPE)?,
            };
            tx.put(entity, NOTE, vec![text(&version)])?;
            Ok(entity)
        })
        .unwrap()
        .0;
    keys.insert(key, entity);
}

/// From the model's initial state, a transaction reads one cluster's range
/// summary, one commit intervenes, and the fence decides.
fn fence(cluster: u64, kind: u64, key: u64) -> bool {
    let home = home();
    let mut keys = BTreeMap::new();
    for key in [0, 1, 2, 100, 101] {
        put(&home, &mut keys, key);
    }
    let probe = home.act(MAIN, |tx| tx.create(NODE, 9, SCOPE)).unwrap().0;
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.cluster_rows(cluster).unwrap();
    tx.put(probe, NOTE, vec![text("probe")]).unwrap();
    if kind == 0 {
        put(&home, &mut keys, key);
    } else {
        let doomed = keys[&key];
        home.act(MAIN, |tx| tx.delete(doomed)).unwrap();
    }
    match home.commit(tx) {
        CommitOutcome::Committed(_) => true,
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged)) => false,
        other => panic!("the fence decided neither way: {other:?}"),
    }
}

#[test]
fn the_writer_fence_matches_the_lean_commit_exactness_vector() {
    let vector = lean_vector::<u64>(FENCE, "fenceVector");
    assert_eq!(vector.len() % 4, 0);
    for row in vector.chunks(4) {
        assert_eq!(fence(row[0], row[1], row[2]), row[3] == 1, "row {row:?}");
    }
}

/// The Lean `sample` batch, written with its operations at `layout`
/// (`layout[i]` is the sample operation written at position `i`). The
/// model's creates differ by discriminator, as the grammar's births do;
/// every output is held by its own entity, placed on MAIN by `holders`.
fn sample(layout: &[usize]) -> NamingBatch<OfEntity> {
    let at = |sample_op: usize| layout.iter().position(|op| *op == sample_op).unwrap();
    let minted = |op, part| NameInput::Minted { op: at(op), part };
    let holder = |slot| EntityId::new(NODE, slot, 0);
    let spec = |discriminator| NameSpec::new(NAMES, b"sample").discriminator(discriminator);
    let parts = [(0, holder(10)), (1, holder(11)), (2, holder(12))];
    let mut batch = NamingBatch::new();
    for op in layout {
        match op {
            0 => batch.birth(holder(1), spec(1)),
            1 => batch.split(minted(0, 0), SplitPosture::MintNew, &parts),
            2 => batch.merge(
                &[minted(1, 2), minted(1, 0)],
                MergePosture::MintNew,
                holder(2),
            ),
            3 => batch.preserve(minted(1, 1), holder(3)),
            4 => batch.birth(holder(5), spec(2)),
            _ => batch.merge(
                &[minted(4, 0), minted(2, 0)],
                MergePosture::MintNew,
                holder(4),
            ),
        };
    }
    batch
}

/// Places every entity `sample` names as a holder: a live name may only
/// sit on a holder that stands.
fn holders(home: &Home) {
    home.act(MAIN, |tx| {
        for slot in [1, 2, 3, 4, 5, 10, 11, 12] {
            tx.insert(EntityId::new(NODE, slot, 0), 0, SCOPE)?;
        }
        Ok(())
    })
    .unwrap();
}

/// Runs the sample batch written at `layout` on `branch`; returns each
/// sample operation's names and every name's lineage parents.
fn minted(
    home: &Home,
    branch: worth_id::BranchId,
    layout: &[usize],
) -> (
    Vec<Vec<PersistentNameId>>,
    BTreeMap<PersistentNameId, Vec<PersistentNameId>>,
) {
    home.act(branch, |tx| {
        let outputs = tx.name(&sample(layout))?;
        let mut by_sample = vec![Vec::new(); layout.len()];
        for (written, op) in layout.iter().enumerate() {
            by_sample[*op] = outputs[written].clone();
        }
        let mut parents = BTreeMap::new();
        for name in by_sample.iter().flatten() {
            let from = tx
                .lineage(*name)?
                .parents()
                .iter()
                .map(|p| p.id())
                .collect();
            parents.insert(name.id(), from);
        }
        let ids = by_sample
            .iter()
            .map(|names| names.iter().map(|name| name.id()).collect())
            .collect();
        Ok((ids, parents))
    })
    .unwrap()
    .0
}

#[test]
fn naming_lineage_matches_the_lean_persistent_naming_vector() {
    let home = home();
    holders(&home);
    let forward = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let permuted = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (names, parents) = minted(&home, forward, &[0, 1, 2, 3, 4, 5]);
    let flat: Vec<PersistentNameId> = names.iter().flatten().copied().collect();
    let index = |name: &PersistentNameId| {
        flat.iter()
            .position(|known| known == name)
            .map_or(999, |at| at as u64)
    };
    let mut observed = Vec::new();
    for name in &flat {
        let mut from: Vec<u64> = parents[name].iter().map(index).collect();
        from.sort_unstable();
        observed.extend([index(name), from.len() as u64]);
        observed.extend(from);
    }
    assert_eq!(observed, lean_vector::<u64>(NAMING, "lineageVector"));
    let (shuffled, _) = minted(&home, permuted, &[4, 0, 1, 2, 5, 3]);
    assert_eq!(shuffled, names);
}

/// The fields the bundle vector writes to `aspect`: `value` first.
fn numbered(aspect: SchemaAspectId, value: u64) -> Vec<Value> {
    match aspect {
        NOTE => vec![text(&value.to_string())],
        _ => vec![Value::Int(value as i64), Value::Int(0)],
    }
}

/// `aspect` of `entity` as the reader sees it: its first field as a
/// number, 0 when absent.
fn shown(view: &ReadView, entity: EntityId, aspect: SchemaAspectId) -> u64 {
    match view.get(entity, aspect).unwrap() {
        None => 0,
        Some(row) => match row.fields()[0].value() {
            Some(Value::Text(number)) => number.parse().unwrap(),
            Some(Value::Int(number)) => *number as u64,
            other => panic!("the vector writes numbers, not {other:?}"),
        },
    }
}

#[test]
fn bundled_aspects_read_diff_and_stamp_as_the_lean_entity_bundle_vector() {
    let vector = lean_vector::<u64>(BUNDLE, "bundleVector");
    assert_eq!(vector.len() % 8, 0);
    let home = home();
    let reader = principal(71);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let (mut entities, mut stamps) = ([None, None], BTreeMap::new());
    for (step, row) in (1u64..).zip(vector.chunks(8)) {
        let &[slot, aspect, op, value, note, readings, mask, newest] = row else {
            unreachable!("rows are eight wide");
        };
        let before = home.view(MAIN, reader, None).unwrap();
        let (known, aspect) = (entities[slot as usize], SchemaAspectId::new(aspect as u32));
        let entity = home
            .act(MAIN, |tx| match (op, known) {
                (0, None) => tx.create(NODE, 1, SCOPE),
                (1, Some(entity)) => tx
                    .put(entity, aspect, numbered(aspect, value))
                    .map(|_| entity),
                (2, Some(entity)) => tx.remove(entity, aspect).map(|_| entity),
                _ => panic!("row {row:?} does not fit its entity's life"),
            })
            .unwrap()
            .0;
        entities[slot as usize] = Some(entity);
        let view = home.view(MAIN, reader, None).unwrap();
        let stamp = view.stamp(entity).unwrap().expect("the entity is visible");
        if op != 2 {
            stamps.insert(step, stamp);
        }
        let changed = (view.diff_from(&before).unwrap().iter())
            .filter(|diff| diff.entity == entity)
            .fold(0, |mask, diff| match diff.aspect {
                NOTE => mask | 1,
                READINGS => mask | 2,
                _ => mask,
            });
        assert_eq!(
            (shown(&view, entity, NOTE), shown(&view, entity, READINGS)),
            (note, readings),
            "step {step} reads {row:?}"
        );
        assert_eq!(changed, mask, "step {step} diffs {row:?}");
        assert_eq!(
            Some(stamp),
            stamps.get(&newest).copied(),
            "step {step} stamps {row:?}"
        );
    }
}

#[test]
fn disclosed_keys_follow_the_same_routing_vector_as_live_pages() {
    use super::fixture::{labelled, LABEL};
    use worth_relational::{Selector, WatchFootprint};
    let home = home();
    let reader = principal(30);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let pages = [1, 2, 3].map(|key| {
        let page = home.subscribe(MAIN, reader).unwrap();
        let range = worth_value::KeyRange::of(&(Value::Int(key)..=Value::Int(key))).unwrap();
        page.narrow(WatchFootprint::new().with(NODE, LABEL).select(
            NODE,
            Selector::Keys {
                aspect: LABEL,
                field: 1,
                ranges: vec![range],
            },
        ))
        .unwrap();
        page
    });
    let mut actual = Vec::new();
    let mut observe = || {
        for page in &pages {
            let poll = page.poll().unwrap();
            assert_eq!(poll.lagged, 0);
            actual.push(poll.changes.len() as u64);
        }
    };
    let row = labelled(&home, "three", 1);
    observe();
    for key in [1, 2] {
        home.act(MAIN, |tx| {
            tx.put(row, LABEL, vec![Value::text("nine"), Value::Int(key)])
        })
        .unwrap();
        observe();
    }
    home.act(MAIN, |tx| tx.delete(row)).unwrap();
    observe();
    assert_eq!(actual, live_vector("routingVector"));
}

#[test]
fn only_readers_of_every_witness_observe_a_birth_and_wake() {
    let paths = include_str!(
        "../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean"
    );
    let pairs =
        include_str!("../../../../proofs/lean/composition/witnessed_settlement/SettledPairs.lean");
    let seen = lean_vector::<usize>(paths, "visibilityVector");
    assert_eq!(seen, lean_vector::<usize>(pairs, "flattenedVector"));
    for (mask, visible) in seen.into_iter().enumerate() {
        assert_eq!(
            super::witnessed_rows::observations(mask),
            (visible, visible)
        );
    }
}

#[test]
fn posting_and_name_routes_match_the_dynamic_vector() {
    use super::fixture::labelled;
    use worth_relational::{NameSelection, PageRoutes, RecordedRead, WatchFootprint};

    let home = home();
    let reader = principal(30);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let [from, to, other, row] = ["from", "to", "other", "pair"].map(|s| labelled(&home, s, 1));
    let watch = |fp| {
        let sub = home.subscribe(MAIN, reader).unwrap();
        sub.narrow(fp).unwrap();
        sub
    };
    let count = |s: &worth_home::Subscription| {
        let poll = s.poll().unwrap();
        assert_eq!(poll.lagged, 0);
        poll.changes.len() as u64
    };
    let mut actual = Vec::new();
    // A posting is keyed by the entity in slot zero of the side aspect.
    // Change it in place so no row birth, move or death can provide a wake.
    let mut page = PageRoutes::recording(&WatchFootprint::new().with(NODE, READINGS));
    page.posting(READINGS, from);
    let view = home.view(MAIN, reader, None).unwrap();
    let partition = watch(page.watch(&view, WatchFootprint::new(), false).unwrap());
    for end in [from, to, other] {
        home.act(MAIN, |tx| {
            tx.put(row, READINGS, vec![Value::Entity(end), Value::Int(0)])
        })
        .unwrap();
        actual.push(count(&partition));
    }
    let mut birth = NamingBatch::<OfEntity>::new();
    birth.birth(from, NameSpec::new(NAMES, b"transfer"));
    let name = home.act(MAIN, |tx| tx.name(&birth)).unwrap().0[0][0];
    let view = home.view(MAIN, reader, None).unwrap();
    let watches = [
        RecordedRead::Resolution(name.id(), NameSelection::Exact.into()),
        RecordedRead::HeldName(from),
        RecordedRead::HeldName(to),
        RecordedRead::HeldName(other),
    ]
    .map(|read| watch(WatchFootprint::new().watch_name(&view, &read).unwrap()));
    let mut transfer = NamingBatch::<OfEntity>::new();
    transfer.preserve(NameInput::Existing(name), to);
    home.act(MAIN, |tx| tx.name(&transfer)).unwrap();
    actual.extend(watches.iter().map(count));
    assert_eq!(actual, live_vector("dynamicVector")[10..17]);
}
