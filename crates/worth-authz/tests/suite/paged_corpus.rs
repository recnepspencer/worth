//! A corpus in a paged store flushes to cold pages, reopens from its root
//! handles without re-indexing, and ranks exactly as the same corpus built
//! on the heap; a store failure refuses the call and changes nothing.

use worth_authz::{
    Ability, Audience, Authorizer, Disclosure, Error, FieldPolicy, GrantTarget, RankedRow,
    RebacPolicy, ScopedCorpus, TextDocument,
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
    world.allow(principal(1), &[Ability::Read], GrantTarget::Branch(MAIN));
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
    documents
        .into_iter()
        .for_each(|document| corpus.upsert(document));
    removed
        .iter()
        .for_each(|&slot| assert!(corpus.remove(row(1 + slot % 4, slot).entity())));
    corpus
}

fn paged_corpus(store: &PageStore) -> ScopedCorpus<PageStore> {
    let (documents, removed) = documents();
    let mut corpus = ScopedCorpus::in_store(FieldPolicy::Open, store.clone()).expect("open field");
    for document in documents {
        corpus.try_upsert(document).expect("upsert");
    }
    for slot in removed {
        assert_eq!(
            corpus.try_remove(row(1 + slot % 4, slot).entity()),
            Ok(true)
        );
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
    rank: impl Fn(&[&str], &Disclosure<'_>, usize) -> Result<Vec<RankedRow>, Error<N>>,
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
    edited
        .try_upsert(late.clone())
        .expect("upsert after reopen");
    heap.upsert(late);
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
    assert_eq!(refused.err(), Some(Error::CorpusStore(Fault::Injected)));
    store.heal();
    let mut corpus =
        ScopedCorpus::from_cold_roots(FieldPolicy::Open, store.clone(), roots).expect("reopen");
    let before = rankings(|q, d, l| corpus.rank(q, d, l));

    store.fail_loads_after(3);
    let stray = TextDocument::new(row(1, 901), ["alpha"]);
    assert_eq!(
        corpus.try_upsert(stray),
        Err(Error::CorpusStore(Fault::Injected))
    );
    assert_eq!(
        corpus.try_remove(row(2, 1).entity()),
        Err(Error::CorpusStore(Fault::Injected))
    );
    let world = world();
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let ranked = corpus.rank(&["alpha"], &Disclosure::at_head(access), 5);
    assert_eq!(ranked, Err(Error::CorpusStore(Fault::Injected)));
    store.heal();
    assert_eq!(
        rankings(|q, d, l| corpus.rank(q, d, l)),
        before,
        "the refused edits left no trace"
    );
}
