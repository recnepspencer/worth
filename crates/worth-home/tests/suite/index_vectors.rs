//! The index and corpus Lean model's conformance vector, replayed against
//! production: after each commit of inserts, rewrites, scope moves and
//! deletes, the ordered index finds the rows `IndexVectors.lean` records
//! and a partly admitted tenant ranks text by the statistics it records.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{Error, Tx, MAIN};
use worth_value::Value;

use super::field_merge_vectors::lean_vector;
use super::fixture::{admit, home, principal, text, LABEL, NODE, NOTE};

const INDEX_VECTORS: &str = include_str!("../../../../proofs/lean/relational/IndexVectors.lean");

/// Reads every scope whole.
const AUDITOR: EntityId = principal(1);
/// Reads scope 1 whole, the even nodes of scope 2, and nothing of scope 3,
/// which is denied it whatever nodes it was granted.
const TENANT: EntityId = principal(2);
const NODES: std::ops::RangeInclusive<u64> = 1..=6;
const WORDS: [&str; 2] = ["alpha", "beta"];

const fn node(slot: u64) -> EntityId {
    EntityId::new(NODE, slot, 0)
}

/// Performs `[kind, entity, cluster, scope, value, first, second]`.
fn perform(tx: &mut Tx, step: &[u64]) -> Result<(), Error> {
    let &[kind, slot, cluster, scope, value, first, second] = step else {
        unreachable!("steps are seven wide");
    };
    let (entity, scope) = (node(slot), ScopeKey::__from_raw_storage(scope));
    if kind == 0 {
        return tx.delete(entity).map(drop);
    }
    match tx.scope_of(entity)? {
        None => tx.insert(entity, cluster, scope)?,
        Some(placed) if placed != scope => tx.move_scope(entity, scope)?,
        Some(_) => {}
    }
    let rank = i64::try_from(value).expect("a small value");
    tx.put(
        entity,
        LABEL,
        vec![text(&format!("node {slot}")), Value::Int(rank)],
    )?;
    let words: Vec<&str> = [(WORDS[0], first), (WORDS[1], second)]
        .into_iter()
        .flat_map(|(word, times)| (0..times).map(move |_| word))
        .collect();
    tx.put(entity, NOTE, vec![text(&words.join(" "))])
}

/// What BM25 gives the recorded candidates over the recorded statistics,
/// best first and equal scores by entity.
fn expected_ranking(statistics: &[u64], candidates: &[u64]) -> Vec<(EntityId, f64)> {
    let number = |count: u64| f64::from(u32::try_from(count).expect("a small count"));
    let &[documents, total, ref holding @ ..] = statistics else {
        unreachable!("a document count and a total length");
    };
    let (documents, average) = (number(documents), number(total) / number(documents));
    let mut ranked: Vec<(EntityId, f64)> = NODES
        .zip(candidates.chunks(3))
        .filter(|(_, candidate)| candidate[0] > 0)
        .map(|(slot, candidate)| {
            let norm = 1.2 * (0.25 + 0.75 * number(candidate[0]) / average);
            let score = candidate[1..].iter().zip(holding).map(|(&times, &held)| {
                let rarity = (1.0 + (documents - number(held) + 0.5) / (number(held) + 0.5)).ln();
                rarity * number(times) * 2.2 / (number(times) + norm)
            });
            (node(slot), score.sum())
        })
        .collect();
    ranked.sort_by(|(left, a), (right, b)| b.total_cmp(a).then(left.cmp(right)));
    ranked
}

#[test]
fn indexes_and_rankings_follow_each_commit_as_the_lean_model_records() {
    let steps = lean_vector(INDEX_VECTORS, "feedVector");
    let answers = lean_vector(INDEX_VECTORS, "answerVector");
    let home = home();
    for scope in 1..=3 {
        admit(
            &home,
            AUDITOR,
            ScopeKey::__from_raw_storage(scope),
            &[Ability::Read],
        );
    }
    admit(
        &home,
        TENANT,
        ScopeKey::__from_raw_storage(1),
        &[Ability::Read],
    );
    let reads = Rights::of(&[Ability::Read]);
    let id = |slot| EntityId::new(TableId::new(95), slot, 0);
    home.act(MAIN, |tx| {
        for slot in NODES.filter(|slot| slot % 2 == 0) {
            let target = GrantTarget::Entity(node(slot));
            tx.grant(&Grant::allow(id(slot), TENANT, reads, target))?;
        }
        let target = GrantTarget::Scope(ScopeKey::__from_raw_storage(3));
        tx.grant(&Grant::deny(id(0), TENANT, reads, target))
    })
    .unwrap();

    let heads = answers.chunks(28);
    assert!(heads.len() > 0 && answers.len().is_multiple_of(28));
    let commits = steps.chunks(8).map(|step| step[0]).max();
    assert_eq!(commits, u64::try_from(heads.len()).ok());
    for (commit, head) in (1..).zip(heads) {
        home.act(MAIN, |tx| {
            steps
                .chunks(8)
                .filter(|step| step[0] == commit)
                .try_for_each(|step| perform(tx, &step[1..]))
        })
        .unwrap();

        let found = home
            .view(MAIN, AUDITOR, None)
            .unwrap()
            .ordered(LABEL, 1, Value::Int(10)..=Value::Int(20))
            .unwrap();
        let finds: Vec<u64> = NODES
            .map(|slot| u64::from(found.contains(&node(slot))))
            .collect();
        assert_eq!(finds, head[..6], "the index after commit {commit}");

        let ranked = home
            .view(MAIN, TENANT, None)
            .unwrap()
            .rank(NOTE, &WORDS, 10)
            .unwrap();
        let expected = expected_ranking(&head[6..10], &head[10..]);
        assert_eq!(
            ranked
                .iter()
                .map(|row| row.row().entity())
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|(entity, _)| *entity)
                .collect::<Vec<_>>(),
            "the ranking after commit {commit}"
        );
        for (row, (entity, score)) in ranked.iter().zip(expected) {
            assert!(
                (row.score().to_f64() - score).abs() < 1e-9,
                "{entity:?} scores {:?}, not {score}, after commit {commit}",
                row.score()
            );
        }
    }
}
