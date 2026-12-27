//! A corpus in a paged store flushes to cold pages, reopens from its root
//! handles without re-indexing, and ranks exactly as the same corpus built
//! on the heap; a store failure refuses the call and changes nothing.

use worth_authz::{
    Ability, Audience, Authorizer, Disclosure, FieldPolicy, GrantTarget, RankedRow, RebacPolicy,
    ScopedCorpus, StoreFault, TextDocument,
};

use super::page_store::{Fault, PageStore};
use super::world::{at, principal, row, FactWorld, Seed, MAIN};

const WORDS: [&str; 12] = [
    "alpha", "beta", "gamma", "delta", "kappa", "lambda", "omega", "sigma", "tau", "phi", "psi",
    "zeta",
];

/// 400 documents over scopes 1-4, some replaced and some removed.
fn documents() -> (Vec<TextDocument>, Vec<u64>) {
    let mut seed = Seed(0xc01d);
    let documents = (0..400)
        .map(|slot| {
            let tokens: Vec<&str> = (0..1 + seed.below(9))
                .map(|_| WORDS[seed.below(WORDS.len() as u64) as usize])
                .collect();
            TextDocument::new(row(1 + slot % 4, slot), tokens)
        })
        .collect();
    (documents, (0..400).step_by(37).collect())
}

/// Alice reads the branch; scope 3 is denied whole and one row of scope 2
/// is denied, so partitions are whole, per-row and hidden.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2, 3, 4]);
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(row(3, 0).scope()),
    );
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(row(2, 6).entity()),
    );
    world
}

fn heap_corpus() -> ScopedCorpus {
    let (documents, removed) = documents();
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("open field");
    for document in documents {
        let Ok(()) = corpus.upsert(document);
    }
    for slot in removed {
        assert_eq!(corpus.remove(row(1 + slot % 4, slot).entity()), Ok(true));
    }
    corpus
}

fn paged_corpus(store: &PageStore) -> ScopedCorpus<PageStore> {
    let (documents, removed) = documents();
    let mut corpus = ScopedCorpus::in_store(FieldPolicy::Open, store.clone()).expect("open field");
    for document in documents {
        corpus.upsert(document).expect("upsert");
    }
    for slot in removed {
        assert_eq!(corpus.remove(row(1 + slot % 4, slot).entity()), Ok(true));
    }
    corpus
}

const QUERIES: [&[&str]; 4] = [
    &["alpha"],
    &["beta", "gamma"],
    &["zeta", "zeta", "psi"],
    &["nowhere"],
];

fn rankings<N>(
    rank: impl Fn(&[&str], &Disclosure<'_>, usize) -> Result<Vec<RankedRow>, StoreFault<N>>,
) -> Vec<Vec<RankedRow>>
where
    N: std::fmt::Debug,
{
    let world = world();
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    QUERIES
        .iter()
        .flat_map(|query| [5, 500].map(|limit| rank(query, &disclosure, limit).expect("rank")))
        .collect()
}

#[test]
fn a_flushed_corpus_reopens_cold_and_ranks_as_the_heap_corpus_does() {
    let expected =
        rankings(|query, disclosure, limit| heap_corpus().rank(query, disclosure, limit));
    assert!(expected.iter().any(|ranked| ranked.len() > 5) && expected.iter().any(Vec::is_empty));

    let store = PageStore::default();
    let resident = paged_corpus(&store);
    assert!(
        resident.roots().is_none(),
        "nothing is persisted before a flush"
    );
    assert_eq!(store.counts().persists, 0);
    let flushed = resident.flush().expect("flush");
    let roots = flushed.roots().expect("every tree is cold after a flush");
    let written = store.counts();
    assert!(written.persists > 4);

    let reopened =
        ScopedCorpus::from_cold_roots(FieldPolicy::Open, store.clone(), roots).expect("reopen");
    let opened = store.counts();
    assert_eq!(
        (opened.loads - written.loads, opened.persists),
        (4, written.persists),
        "one root load per tree"
    );
    assert_eq!(reopened.len(), heap_corpus().len());
    assert_eq!(
        rankings(|query, disclosure, limit| reopened.rank(query, disclosure, limit)),
        expected
    );
    assert!(
        store.counts().loads > opened.loads,
        "ranking reads cold pages"
    );
    assert_eq!(
        store.counts().persists,
        written.persists,
        "reading persists nothing"
    );

    let mut edited = reopened;
    let mut heap = heap_corpus();
    let late = TextDocument::new(row(1, 900), ["alpha", "alpha", "omega"]);
    edited.upsert(late.clone()).expect("upsert after reopen");
    let Ok(()) = heap.upsert(late);
    assert_eq!(
        rankings(|q, d, l| edited.rank(q, d, l)),
        rankings(|q, d, l| heap.rank(q, d, l))
    );
    edited.flush().expect("flush again");
    let rewritten = store.counts().persists - written.persists;
    assert!(
        rewritten < written.persists / 4,
        "a second flush writes only the {rewritten} touched nodes"
    );
}

#[test]
fn a_store_failure_refuses_the_call_and_leaves_the_corpus_unchanged() {
    let store = PageStore::default();
    let roots = paged_corpus(&store)
        .flush()
        .expect("flush")
        .roots()
        .expect("cold");
    store.fail_loads_after(0);
    let refused = ScopedCorpus::from_cold_roots(FieldPolicy::Open, store.clone(), roots.clone());
    assert_eq!(refused.err(), Some(StoreFault::Storage(Fault::Injected)));
    store.heal();
    let mut corpus =
        ScopedCorpus::from_cold_roots(FieldPolicy::Open, store.clone(), roots).expect("reopen");
    let before = rankings(|q, d, l| corpus.rank(q, d, l));

    store.fail_loads_after(3);
    let stray = TextDocument::new(row(1, 901), ["alpha"]);
    assert_eq!(
        corpus.upsert(stray),
        Err(Fault::Injected),
        "the store's own error, not a wrapped refusal"
    );
    assert_eq!(corpus.remove(row(2, 1).entity()), Err(Fault::Injected));
    let world = world();
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let ranked = corpus.rank(&["alpha"], &Disclosure::at_head(access), 5);
    assert_eq!(ranked, Err(StoreFault::Storage(Fault::Injected)));
    store.heal();
    assert_eq!(
        rankings(|q, d, l| corpus.rank(q, d, l)),
        before,
        "the refused edits left no trace"
    );
}

#[test]
fn a_batch_on_cold_roots_preserves_scope_counts_and_rankings_even_after_a_failed_attempt() {
    use worth_authz::{CorpusEdit, RowRef};
    use worth_id::ScopeKey;
    use worth_ptree::{Count, NodeBody, NodeStore};

    let store = PageStore::default();
    let mut batch = paged_corpus(&store).flush().expect("initial flush");
    let mut sequential = heap_corpus();
    let mut seed = Seed(0xb47c);
    let mut edits = Vec::new();
    let mut final_scopes = std::collections::BTreeMap::new();
    for slot in (0..400).filter(|s| s % 37 != 0) {
        let original = row(1 + slot % 4, slot);
        final_scopes.insert(original.entity(), original.scope());
    }
    for _ in 0..300 {
        let slot = seed.below(450);
        let entity = row(1 + slot % 4, slot).entity();
        if seed.below(4) == 0 {
            edits.push(CorpusEdit::Remove(entity));
            final_scopes.remove(&entity);
            sequential.remove(entity).expect("remove");
        } else {
            let scope = ScopeKey::__from_raw_storage(1 + seed.below(4));
            let tokens =
                (0..seed.below(10)).map(|_| WORDS[seed.below(WORDS.len() as u64) as usize]);
            let doc = TextDocument::new(RowRef::new(entity, scope), tokens);
            edits.push(CorpusEdit::Upsert(doc.clone()));
            final_scopes.insert(entity, scope);
            sequential.upsert(doc).expect("upsert");
        }
    }
    // Refuse the last load, after other trees have already been edited.
    let before = store.counts().loads;
    batch
        .clone()
        .edit_batch(edits.clone())
        .expect("measure loads");
    store.fail_loads_after(store.counts().loads - before - 1);
    assert_eq!(batch.edit_batch(edits.clone()), Err(Fault::Injected));
    store.heal();
    assert!(batch.roots().is_some(), "no edited root was installed");
    batch.edit_batch(edits).expect("apply batch");
    let roots = batch
        .flush()
        .expect("flush batch")
        .roots()
        .expect("cold roots");
    let counts = <PageStore as NodeStore<ScopeKey, u64, Count>>::load(
        &store,
        roots.scopes().expect("populated scopes"),
    )
    .expect("load scopes");
    let NodeBody::Leaf(scopes) = counts.body() else {
        panic!("four scopes fit in one leaf")
    };
    let mut expected = std::collections::BTreeMap::new();
    for &scope in final_scopes.values() {
        *expected.entry(scope).or_insert(0u64) += 1;
    }
    assert_eq!(scopes, expected.into_iter().collect::<Vec<_>>());
    let reopened =
        ScopedCorpus::from_cold_roots(FieldPolicy::Open, store, roots).expect("reopen batch");
    assert_eq!(reopened.len(), final_scopes.len());
    assert_eq!(
        rankings(|q, d, l| reopened.rank(q, d, l)),
        rankings(|q, d, l| sequential.rank(q, d, l))
    );
}
