//! Postings give each term's documents and document frequency.
use std::collections::{BTreeMap, BTreeSet};

use worth_ptree::{HeapNodeStore, Postings};

use crate::Seed;

#[test]
fn document_frequency_and_documents_match_an_inverted_map() {
    let mut postings = Postings::new(HeapNodeStore::new());
    let mut oracle: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let mut seed = Seed(0x1ee7);
    for document in 0..1_500 {
        let terms: Vec<u64> = (0..1 + seed.below(6)).map(|_| seed.below(60)).collect();
        for term in &terms {
            oracle.entry(*term).or_default().insert(document);
        }
        postings.add(document, terms);
    }
    for document in (0..1_500).step_by(7) {
        let terms: Vec<u64> = (0..60).collect();
        postings.remove(document, terms);
        oracle.values_mut().for_each(|documents| {
            documents.remove(&document);
        });
    }
    for term in 0..61 {
        let expected = oracle.get(&term).cloned().unwrap_or_default();
        assert_eq!(
            postings.document_frequency(&term),
            expected.len() as u64,
            "term {term}"
        );
        assert!(
            postings.documents(&term).iter().eq(expected.iter()),
            "term {term}"
        );
    }
}
