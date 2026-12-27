//! BM25 over the visible corpus: agreement with an independent scorer, one
//! global ranking across partitions, and index maintenance.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{
    Ability, Audience, Authorizer, Disclosure, Error, FieldPolicy, GrantTarget, PartitionAccess,
    RankedRow, RebacPolicy, Rights, RowRef, ScopedCorpus, TextDocument,
};
use worth_id::ScopeKey;

use super::world::{at, principal, row, FactWorld, MAIN};

/// Textbook BM25 (k1 = 1.2, b = 0.75) over exactly `visible`, written
/// independently of the crate: platform `ln`, plain maps.
fn oracle(visible: &BTreeMap<RowRef, Vec<&str>>, query: &[&str]) -> Vec<(RowRef, f64)> {
    let terms: BTreeSet<&str> = query.iter().copied().collect();
    let documents = visible.len() as f64;
    let average = visible.values().map(Vec::len).sum::<usize>() as f64 / documents;
    let mut scored: Vec<(RowRef, f64)> = visible
        .iter()
        .filter_map(|(&at, words)| {
            let mut score = 0.0;
            let mut matched = false;
            for term in &terms {
                let tf = words.iter().filter(|word| *word == term).count() as f64;
                if tf == 0.0 {
                    continue;
                }
                matched = true;
                let df = visible.values().filter(|doc| doc.contains(term)).count() as f64;
                let idf = (1.0 + (documents - df + 0.5) / (df + 0.5)).ln();
                let norm = 1.2 * (0.25 + 0.75 * words.len() as f64 / average);
                score += idf * tf * 2.2 / (tf + norm);
            }
            matched.then_some((at, score))
        })
        .collect();
    scored.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then(left.0.entity().cmp(&right.0.entity()))
    });
    scored
}

fn rank(
    world: &FactWorld,
    corpus: &ScopedCorpus,
    query: &[&str],
    limit: usize,
) -> Result<Vec<RankedRow>, Error> {
    let policy = RebacPolicy::new();
    let access =
        Authorizer::new(world, &policy).access(Audience::new(principal(1), MAIN, at(0)))?;
    Ok(corpus.rank(query, &Disclosure::at_head(access), limit)?)
}

fn assert_agrees(ranked: &[RankedRow], expected: &[(RowRef, f64)]) {
    assert_eq!(ranked.len(), expected.len());
    for (got, (row, score)) in ranked.iter().zip(expected) {
        assert_eq!(got.row(), *row);
        let got = got.score().to_f64();
        assert!(
            (got - score).abs() <= 1e-12 * score.abs().max(1.0),
            "{got} vs {score}"
        );
    }
}

#[test]
fn one_global_ranking_beats_merged_per_partition_rankings() {
    // Scope 1: every document holds "alpha", so its own idf is tiny. Scope 2:
    // one document in five holds it once in a long text, so its own idf is
    // large. Ranked against the visible union, the term-dense scope-1
    // document must win; a merge of per-partition rankings would pick scope 2.
    let mut docs: BTreeMap<RowRef, Vec<&str>> = BTreeMap::new();
    docs.insert(row(1, 0), vec!["alpha", "alpha", "alpha"]);
    for slot in 1..6 {
        docs.insert(row(1, slot), vec!["alpha", "gamma"]);
    }
    docs.insert(row(2, 0), vec!["alpha", "beta", "beta", "beta", "beta"]);
    for slot in 1..5 {
        docs.insert(row(2, slot), vec!["beta", "delta"]);
    }
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2]);
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("indexes");
    for (&at, words) in &docs {
        let Ok(()) = corpus.upsert(TextDocument::new(at, words));
    }
    let ranked = rank(&world, &corpus, &["alpha"], 3).expect("ranks");
    assert_eq!(ranked[0].row(), row(1, 0));
    let mut expected = oracle(&docs, &["alpha"]);
    expected.truncate(3);
    assert_agrees(&ranked, &expected);
}

#[test]
fn ranking_matches_the_independent_scorer_over_the_visible_rows() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(row(2, 2).entity()),
    );
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(row(1, 3).entity()),
    );
    let words = ["alpha", "beta", "gamma", "delta"];
    let mut seed = super::world::Seed(0xd0c5);
    let mut all: BTreeMap<RowRef, Vec<&str>> = BTreeMap::new();
    for scope in 1..=3 {
        for slot in 0..8 {
            let length = 1 + seed.below(7);
            let text = (0..length).map(|_| words[seed.below(4) as usize]).collect();
            all.insert(row(scope, slot), text);
        }
    }
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("indexes");
    for (&at, text) in &all {
        let Ok(()) = corpus.upsert(TextDocument::new(at, text));
    }
    let visible: BTreeMap<RowRef, Vec<&str>> = all
        .iter()
        .filter(|(at, _)| (at.scope().get() == 1 && **at != row(1, 3)) || **at == row(2, 2))
        .map(|(at, text)| (*at, text.clone()))
        .collect();
    let ranked = rank(&world, &corpus, &["alpha", "delta"], 100).expect("ranks");
    assert_agrees(&ranked, &oracle(&visible, &["alpha", "delta"]));
}

#[test]
fn a_partition_denied_whole_adds_nothing_to_ranking_statistics() {
    // Scope 2 is denied as a whole, so ranking skips it without looking at
    // its rows. Its documents are term-dense and numerous: counting them
    // would shift idf and average length, and surface its rows.
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2]);
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(2)),
    );
    let mut all: BTreeMap<RowRef, Vec<&str>> = BTreeMap::new();
    all.insert(row(1, 0), vec!["alpha", "beta"]);
    all.insert(row(1, 1), vec!["beta", "gamma", "gamma"]);
    all.insert(row(1, 2), vec!["alpha"]);
    for slot in 0..6 {
        all.insert(row(2, slot), vec!["alpha", "alpha", "alpha", "alpha"]);
    }
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("indexes");
    for (&at, words) in &all {
        let Ok(()) = corpus.upsert(TextDocument::new(at, words));
    }
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let reading = Rights::of(&[Ability::Read]);
    assert_eq!(
        Disclosure::at_head(access).partition_access(ScopeKey::__from_raw_storage(2), reading),
        PartitionAccess::Hidden
    );
    let visible: BTreeMap<RowRef, Vec<&str>> = all
        .iter()
        .filter(|(at, _)| at.scope() == ScopeKey::__from_raw_storage(1))
        .map(|(at, words)| (*at, words.clone()))
        .collect();
    let ranked = rank(&world, &corpus, &["alpha", "beta"], 10).expect("ranks");
    assert_agrees(&ranked, &oracle(&visible, &["alpha", "beta"]));
}

#[test]
fn a_sensitive_text_field_counts_only_for_readers_of_sensitive_fields() {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2]);
    let mut corpus = ScopedCorpus::new(FieldPolicy::Sensitive).expect("indexes");
    let Ok(()) = corpus.upsert(TextDocument::new(row(1, 1), ["alpha"]));
    assert_eq!(rank(&world, &corpus, &["alpha"], 5), Ok(vec![]));
    world.allow(
        principal(1),
        &[Ability::ReadSensitive],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    assert_eq!(
        rank(&world, &corpus, &["alpha"], 5).expect("ranks").len(),
        1
    );
    assert_eq!(
        ScopedCorpus::new(FieldPolicy::Secret).err(),
        Some(Error::SecretFieldNotIndexable)
    );
}

#[test]
fn equal_scores_rank_by_entity_in_whatever_scope_each_row_is() {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2, 3]);
    for scopes in [[1, 1, 1, 1], [3, 1, 2, 1], [3, 2, 1, 1]] {
        let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("indexes");
        for (scope, slot) in scopes.into_iter().zip(0..) {
            let at = RowRef::new(row(1, slot).entity(), ScopeKey::__from_raw_storage(scope));
            let Ok(()) = corpus.upsert(TextDocument::new(at, ["alpha", "beta"]));
        }
        let best: Vec<u64> = (rank(&world, &corpus, &["alpha"], 2).expect("ranks").iter())
            .map(|hit| hit.row().entity().slot())
            .collect();
        assert_eq!(best, [0, 1], "{scopes:?}");
    }
}

#[test]
fn replacing_and_removing_documents_keeps_the_index_exact() {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2]);
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("indexes");
    let Ok(()) = corpus.upsert(TextDocument::new(row(1, 1), ["alpha", "beta"]));
    let Ok(()) = corpus.upsert(TextDocument::new(row(1, 2), ["beta"]));
    let moved = RowRef::new(row(1, 1).entity(), ScopeKey::__from_raw_storage(2));
    let Ok(()) = corpus.upsert(TextDocument::new(moved, ["gamma"]));
    assert_eq!(corpus.len(), 2, "re-scoping replaces the entity's document");
    assert_eq!(rank(&world, &corpus, &["alpha"], 5), Ok(vec![]));
    assert_eq!(
        rank(&world, &corpus, &["gamma"], 5).expect("ranks")[0].row(),
        moved
    );
    assert_eq!(corpus.remove(moved.entity()), Ok(true));
    assert_eq!(corpus.remove(moved.entity()), Ok(false));
    assert_eq!(rank(&world, &corpus, &["beta"], 0), Err(Error::ZeroLimit));
    assert_eq!(rank(&world, &corpus, &["beta"], 5).expect("ranks").len(), 1);
}

#[test]
fn corpus_batch_moves_replace_old_terms_and_count_only_the_final_visible_documents() {
    use worth_authz::CorpusEdit::{Remove, Upsert};
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2]);
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("open field");
    let a = row(1, 1);
    let b = row(1, 2);
    let c = row(2, 3);
    let hidden = RowRef::new(a.entity(), ScopeKey::__from_raw_storage(3));
    let moved = RowRef::new(c.entity(), ScopeKey::__from_raw_storage(1));
    let put = |at, tokens: &[&str]| Upsert(TextDocument::new(at, tokens));
    corpus
        .edit_batch([put(a, &["old"]), put(b, &["beta", "old"]), put(c, &["old"])])
        .expect("initial documents");
    let mut sequential = corpus.clone();
    let edits = [
        put(a, &["discarded"]),
        Remove(c.entity()),
        put(hidden, &["secret", "beta", "beta"]),
        put(b, &["beta", "beta", "alpha"]),
        put(moved, &["alpha"]),
        put(row(2, 4), &["discarded"]),
        put(row(1, 5), &[]),
        Remove(row(2, 4).entity()),
    ];
    for edit in edits.clone() {
        match edit {
            Upsert(doc) => sequential.upsert(doc).expect("upsert"),
            Remove(id) => {
                sequential.remove(id).expect("remove");
            }
        }
    }
    corpus.edit_batch(edits).expect("apply batch");
    assert_eq!(corpus.len(), 4);
    let visible = BTreeMap::from([
        (b, vec!["beta", "beta", "alpha"]),
        (moved, vec!["alpha"]),
        (row(1, 5), vec![]),
    ]);
    let query = ["alpha", "beta", "old", "discarded", "secret"];
    let actual = rank(&world, &corpus, &query, 10).expect("batch ranking");
    assert_eq!(
        actual,
        rank(&world, &sequential, &query, 10).expect("sequential ranking")
    );
    assert_agrees(&actual, &oracle(&visible, &query));
}
