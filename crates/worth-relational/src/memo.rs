//! Durable memo rows are derived state, so a home may forget any of them:
//! the reading recomputes. A sweep picks the rows no reading can use again
//! and, past the retained count, the ones saved longest ago. It reads rows
//! as stored, never the blobs their outputs spilled to. What it picked is
//! decided again on the root the deletions publish onto: a row saved again
//! meanwhile survives, and so do aged ones no longer in excess.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use worth_id::{usize_to_u64, BranchId, CommitId, Stamp};

use crate::commit::{DbRoot, RootDelta};
use crate::rows::{LoggedWrite, RowKey, RowVersion, Scope, StoredCell, SystemCluster};
use crate::Error;

/// What the layout its writer gave a memo row says of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoStanding {
    /// No reading of the installed program can answer from it.
    Superseded,
    /// It answers readers of `branch` while its history holds `at`.
    Computed { branch: BranchId, at: CommitId },
}

/// How much one sweep step may read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoSweepLimits {
    max_rows: usize,
    max_commits: usize,
}

impl MemoSweepLimits {
    /// At most `max_rows` memo rows, and at least one, and `max_commits`
    /// commits, those the rows name included, to tell whether their branches
    /// still hold them. A commit left undecided keeps its rows.
    pub const fn new(max_rows: usize, max_commits: usize) -> Self {
        Self {
            max_rows: if max_rows == 0 { 1 } else { max_rows },
            max_commits,
        }
    }
}

/// The last memo row a sweep examined.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoCursor(RowKey);

/// The rows one sweep step picked, each at the stamp it was judged at.
pub struct MemoSweep {
    stale: Vec<(RowKey, Stamp)>,
    /// Usable rows past the retained count, the oldest saved first.
    aged: Vec<(RowKey, Stamp)>,
    retained: u64,
    examined: usize,
    next: Option<MemoCursor>,
}

impl MemoSweep {
    pub fn examined(&self) -> usize {
        self.examined
    }

    /// Where the next step resumes; `None` once every row was examined.
    pub fn next(&self) -> Option<MemoCursor> {
        self.next
    }

    pub fn is_empty(&self) -> bool {
        self.stale.is_empty() && self.aged.is_empty()
    }
}

/// What retiring a step's rows comes to.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoRetired {
    pub rows: usize,
    /// Rows the home still holds over its retained count.
    pub excess: u64,
}

/// How many of `kept` examined rows to retire when `held` rows are `over`
/// their retained count: the examined share of the excess, rounded up. Rows
/// lie in digest order, so a step's are a fair sample of all of them; one
/// that examines every row retires the excess exactly.
fn share(kept: usize, over: u64, held: u64) -> usize {
    let kept = u128::from(usize_to_u64(kept));
    let share = (kept * u128::from(over)).div_ceil(u128::from(held.max(1)));
    usize::try_from(share).unwrap_or(usize::MAX)
}

impl DbRoot {
    /// One step over the memo rows after `from`: those `standing` finds
    /// superseded or computed on a branch that is gone or at a commit its
    /// history no longer holds, and the oldest saved of the rest while the
    /// home holds over `retained`.
    pub fn sweep_memos(
        &self,
        from: Option<MemoCursor>,
        limits: MemoSweepLimits,
        retained: u64,
        standing: impl Fn(&StoredCell) -> MemoStanding,
    ) -> Result<MemoSweep, Error> {
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::Memo.id());
        let start = from.map_or(Bound::Included(*range.start()), |last| {
            Bound::Excluded(last.0)
        });
        let (mut full, mut page) = (false, Vec::new());
        self.home_rows.tree().visit_while(
            (start, Bound::Included(*range.end())),
            false,
            |key, row| {
                full = page.len() >= limits.max_rows;
                if let (false, RowVersion::Cell { stamp, cell }) = (full, row) {
                    page.push((*stamp, *key, standing(cell)));
                }
                !full
            },
        )?;
        let next = page.last().filter(|_| full);
        let next = next.map(|(_, key, _)| MemoCursor(*key));
        self.judge_memos(page, next, limits, retained)
    }

    fn judge_memos(
        &self,
        page: Vec<(Stamp, RowKey, MemoStanding)>,
        next: Option<MemoCursor>,
        limits: MemoSweepLimits,
        retained: u64,
    ) -> Result<MemoSweep, Error> {
        let examined = page.len();
        let gone = self.lost_commits(page.iter().map(|(.., standing)| *standing), limits)?;
        let (stale, mut kept): (Vec<_>, Vec<_>) =
            page.into_iter()
                .partition(|(_, _, standing)| match standing {
                    MemoStanding::Superseded => true,
                    MemoStanding::Computed { branch, at } => gone.contains(&(*branch, *at)),
                });

        let held = (self.memo_rows()?).saturating_sub(usize_to_u64(stale.len()));
        let aged = share(kept.len(), held.saturating_sub(retained), held);
        kept.sort_unstable_by_key(|(stamp, key, _)| (*stamp, *key));
        kept.truncate(aged);
        let picked = |rows: Vec<_>| rows.into_iter().map(|(stamp, key, _)| (key, stamp));
        Ok(MemoSweep {
            stale: picked(stale).collect(),
            aged: picked(kept).collect(),
            retained,
            examined,
            next,
        })
    }

    fn memo_rows(&self) -> Result<u64, Error> {
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::Memo.id());
        Ok(self.home_rows.range_stamp(&range)?.count)
    }

    /// The commits memos were computed at that are not, as a reader would
    /// find with [`branch_commit`](Self::branch_commit), of their branch.
    fn lost_commits(
        &self,
        memos: impl Iterator<Item = MemoStanding>,
        limits: MemoSweepLimits,
    ) -> Result<BTreeSet<(BranchId, CommitId)>, Error> {
        let mut computed = BTreeMap::<_, BTreeSet<_>>::new();
        for memo in memos {
            if let MemoStanding::Computed { branch, at } = memo {
                computed.entry(branch).or_default().insert(at);
            }
        }
        let mut budget = limits.max_commits;
        let mut lost = BTreeSet::new();
        for (branch, commits) in computed {
            let gone = match self.branches.get(&branch) {
                Some(reference) => {
                    let tips = [Some(reference.head), reference.redo_tip];
                    let tips = tips.into_iter().flatten().collect();
                    self.graph.unreached(&tips, &commits, &mut budget)?
                }
                None => commits,
            };
            lost.extend(gone.into_iter().map(|at| (branch, at)));
        }
        Ok(lost)
    }

    /// Deletes what `sweep` picked and this root still holds as judged, of
    /// the aged rows only as many as it still holds in excess: another step
    /// may have retired it meanwhile. `None` when nothing is left to delete.
    pub fn retire_memos(
        &self,
        sweep: &MemoSweep,
    ) -> Result<(Option<RootDelta>, MemoRetired), Error> {
        let held = self.memo_rows()?;
        let excess = |retired: usize| {
            let left = held.saturating_sub(usize_to_u64(retired));
            left.saturating_sub(sweep.retained)
        };
        let mut writes = Vec::new();
        let picked = (sweep.stale.iter().map(|row| (row, false)))
            .chain(sweep.aged.iter().map(|row| (row, true)));
        for ((key, judged), aged) in picked {
            if aged && excess(writes.len()) == 0 {
                break;
            }
            let row = self.home_rows.tree().get(key)?;
            if let Some(RowVersion::Cell { stamp, .. }) = row.as_deref()
                && stamp == judged
            {
                writes.push(LoggedWrite::authored(*key, None));
            }
        }
        let retired = MemoRetired {
            rows: writes.len(),
            excess: excess(writes.len()),
        };
        let delta = (retired.rows > 0).then(|| RootDelta::transaction(Vec::new(), writes));
        Ok((delta, retired))
    }
}

mod stored;

pub use stored::{
    memo_metadata, memo_row, memo_standing, DirectDisclosure, MemoMetadata, MemoWitness,
};
