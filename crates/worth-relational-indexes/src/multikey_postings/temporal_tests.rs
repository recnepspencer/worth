//! Seeded transitions against independent table truth at the posting owner.
use super::{search_oracle::brute_force, *};
use std::collections::BTreeMap;

type Index = MultikeyPostingIndex<u32, u64>;
type Table = BTreeMap<u64, Document>;

#[derive(Clone)]
struct Document {
    disclosed: bool,
    length: u64,
    postings: Vec<(u32, u64)>,
}
impl Document {
    fn disclosed(&self) -> Option<(&[(u32, u64)], u64)> {
        self.disclosed.then_some((&self.postings, self.length))
    }
}

struct Image {
    table: Table,
    index: Index,
}

impl Image {
    fn fork(&self) -> Self {
        Self {
            table: self.table.clone(),
            index: self.index.edit(),
        }
    }

    fn change(&mut self, row: u64, next: Option<Document>) {
        let before = self
            .table
            .get(&row)
            .and_then(Document::disclosed)
            .map(|value| value.0);
        let after = next.as_ref().and_then(Document::disclosed);
        self.index.apply_row_delta(row, before, after);
        if let Some(next) = next {
            self.table.insert(row, next);
        } else {
            self.table.remove(&row);
        }
    }

    fn check(&self, query: &[u32], seed: u64, step: u64) {
        let disclosed: Vec<_> = self
            .table
            .iter()
            .filter(|(_, doc)| doc.disclosed)
            .map(|(&id, doc)| (id, doc.length, doc.postings.clone()))
            .collect();
        let result = top_k_bm25(&self.index, query, 10, |_| Ok::<_, ()>(())).unwrap();
        assert_eq!(
            (result.stats, result.hits),
            brute_force(&disclosed, query, 10),
            "seed {seed} step {step}",
        );
    }

    fn checkpoint(&mut self, basis: u64, corrupt: bool) {
        let context = AuthorityReopenContext {
            expected_incarnation: 1,
            expected_lineage: [2; 32],
            expected_domain_identity: "search".into(),
            expected_domain_version: 1,
            authoritative_data_basis: basis,
        };
        let mut sealed = seal_persisted_pages(
            &self.index,
            PersistedMultikeyIndexStamp {
                basis_version: basis,
                branch_incarnation: context.expected_incarnation,
                branch_lineage: context.expected_lineage,
                domain_identity: context.expected_domain_identity.clone(),
                domain_version: context.expected_domain_version,
            },
        )
        .unwrap();
        if corrupt && let Some(page) = sealed.manifest.posting_headers.first_mut() {
            page.sha256[0] ^= 1;
        }
        match reopen_persisted_pages(&context, Some(&sealed), &[]) {
            PersistedIndexReopenOutcome::Ready(reopened) => {
                assert!(
                    !corrupt || sealed.posting_pages.is_empty(),
                    "damaged page admitted"
                );
                self.index = reopened;
            }
            PersistedIndexReopenOutcome::Rebuilding => {
                assert!(
                    corrupt && !sealed.posting_pages.is_empty(),
                    "intact root rejected"
                );
                self.index = Index::rebuild(self.table.iter().filter_map(|(&row, doc)| {
                    doc.disclosed().map(|(terms, len)| (row, terms, len))
                }));
            }
        }
    }
}

#[test]
fn temporal_postings_match_disclosed_table_under_seeded_edits_and_reopen() {
    for seed in 0..256 {
        let mut rng = SplitMix(seed);
        let mut current = Image {
            table: Table::new(),
            index: Index::new(),
        };
        let mut undo = Vec::new();
        let mut redo = Vec::new();
        let mut branch = None;
        for row in 1..=80 {
            current.change(row, Some(rng.document()));
        }
        for step in 1..=64 {
            let row = 1 + rng.next() % 100;
            match rng.next() % 16 {
                0 => current.checkpoint(step, false),
                1 => current.checkpoint(step, true),
                2 => branch = Some(current.fork()),
                3 => {
                    if let Some(branch) = &mut branch {
                        std::mem::swap(&mut current, branch);
                        undo.clear();
                        redo.clear();
                    }
                }
                4 => {
                    if let Some(previous) = undo.pop() {
                        redo.push(std::mem::replace(&mut current, previous));
                    }
                }
                5 => {
                    if let Some(next) = redo.pop() {
                        undo.push(std::mem::replace(&mut current, next));
                    }
                }
                operation => {
                    undo.push(current.fork());
                    redo.clear();
                    let document = match operation {
                        6 => None,
                        7 => current.table.get(&row).cloned().map(|mut doc| {
                            doc.disclosed = !doc.disclosed;
                            doc
                        }),
                        _ => Some(rng.document()),
                    };
                    current.change(row, document);
                }
            }
            current.check(&[1, 2 + (rng.next() % 3) as u32, 1], seed, step);
            if let Some(branch) = &branch {
                branch.check(&[1, 3], seed, step);
            }
        }
    }
}

struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn document(&mut self) -> Document {
        Document {
            disclosed: self.next() % 5 != 0,
            length: self.next() % 240,
            postings: vec![
                (1, self.next() % 60),
                (2 + (self.next() % 3) as u32, self.next() % 20),
            ],
        }
    }
}
