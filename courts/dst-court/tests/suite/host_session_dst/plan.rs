//! What the driver knows of the world, shared by both twins: the docs it
//! made and where each is filed, the feature branch, the keyed runs and
//! the retention watermark they were retired under, and the effects sent.

use worth_query_decl::EntityRef;
use worth_query_host::BranchId;

use super::keyed::Key;
use super::ops::{Answer, Op};
use super::program::Doc;

#[derive(Default)]
pub struct Plan {
    /// Each doc as each twin minted it: hidden writes move the ids a twin
    /// mints, never what alice observes of them.
    pub docs: Vec<[EntityRef<Doc>; 2]>,
    /// The folder each doc is filed in, by index into `docs`.
    pub folder_of: Vec<usize>,
    pub feature: Option<[BranchId; 2]>,
    pub forks: u64,
    pub keys: Vec<Key>,
    /// The retention watermark retiring keyed runs has raised, in
    /// microseconds; it never falls.
    pub watermark: Option<i64>,
    /// Each effect sent, as each twin's ledger numbers it.
    pub effects: Vec<[u64; 2]>,
    /// Operations run so far; numbers each effect sent.
    pub ops: u64,
}

impl Plan {
    /// Takes in what `op` answered.
    /// Doc `index` in `twin`.
    pub fn doc(&self, index: usize, twin: usize) -> EntityRef<Doc> {
        self.docs[index][twin]
    }

    /// The feature branch in `twin`.
    pub fn feature(&self, twin: usize) -> Option<BranchId> {
        self.feature.map(|feature| feature[twin])
    }

    /// The index of `doc` of `twin`.
    pub fn index(&self, doc: EntityRef<Doc>, twin: usize) -> Option<usize> {
        self.docs.iter().position(|minted| minted[twin] == doc)
    }

    /// Takes in what `op` answered in each twin.
    pub fn absorb(&mut self, op: &Op, answers: &[Answer], now: i64) {
        self.ops += 1;
        let minted = |answers: &[Answer]| match answers {
            [Answer::Doc(a), Answer::Doc(b)] => Some([*a, *b]),
            _ => None,
        };
        let forked = match answers {
            [Answer::Forked { feature: a, .. }, Answer::Forked { feature: b, .. }] => {
                Some([*a, *b])
            }
            _ => None,
        };
        let effect = match answers {
            [Answer::Effect(a), Answer::Effect(b)] => Some([*a, *b]),
            _ => None,
        };
        let (minted, answer) = (
            minted(answers),
            answers.first().cloned().unwrap_or(Answer::Done),
        );
        match (op, &answer) {
            (Op::Insert { folder, .. } | Op::ForkWrite { folder, .. }, Answer::Doc(_)) => {
                self.docs.extend(minted);
                self.folder_of.push(*folder);
            }
            (Op::Keyed(run), Answer::Doc(_)) => {
                self.keys.push(run.key(self, now));
                self.docs.extend(minted);
                self.folder_of.push(0);
            }
            (Op::Retire { secs }, Answer::Note(_)) => {
                let cutoff = now - (*secs * 1_000_000) as i64;
                self.watermark = Some(self.watermark.map_or(cutoff, |mark| mark.max(cutoff)));
            }
            (Op::Drive { .. }, Answer::Effect(_)) => {
                if let Some(id) = effect.filter(|id| !self.effects.contains(id)) {
                    self.effects.push(id);
                }
            }
            (Op::Refile { doc, to }, Answer::Done) => self.folder_of[*doc] = *to,
            (Op::Fork, Answer::Forked { .. }) => {
                self.feature = forked;
                self.forks += 1;
            }
            (Op::Fault { .. }, Answer::Doc(_)) => {
                self.docs.extend(minted);
                self.folder_of.push(0);
            }
            _ => {}
        }
    }
}
