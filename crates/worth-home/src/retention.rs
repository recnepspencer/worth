//! Retiring what a home need not keep: history lines and memo rows.
//!
//! Both decide on a root they read without a lock, so both decide again on
//! the root they publish onto. Two passes over the lines can each spare the
//! line the other deletes: the deletion counts the lines again, and
//! whichever pass comes second finds nothing to do.

use worth_id::BranchId;

use super::noted::deletable;
use super::record_edit::Records;
use super::Home;
use crate::Error;
use worth_relational::{
    admit, DeleteBranchOp, MemoCursor, MemoRetired, MemoStanding, MemoSweep, MemoSweepLimits,
    RefOp, RetireMemosOp, RootDelta, StoredCell,
};

/// What became of a line retention asked to retire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineRetirement {
    /// The line is gone and its record says it was truncated.
    Retired,
    /// No record names the line: another pass retired it first.
    AlreadyGone,
    /// This line still connects a descendant to its gesture.
    HasDescendants,
    /// The retention budget for this line has not been exceeded.
    WithinRetention,
}

impl super::HomeRecords {
    /// Candidates sharing the new line's retention budget, oldest first.
    pub fn retention_lines(&self, line: BranchId) -> Result<Vec<super::HistoryLine>, Error> {
        let mut lines = self.history_lines()?;
        // A gesture can close between the undo and this best-effort pass.
        if !self.root.branches.contains_key(&line) {
            return Ok(Vec::new());
        }
        let owners = super::git::gesture_owners(&self.root, &lines);
        lines.retain(|item| owners.get(&item.line()) == owners.get(&line));
        Ok(lines)
    }
}

impl Home {
    /// Runs one sweep step over the memo rows ([`DbRoot::sweep_memos`]) and
    /// retires what it picked. The step reads the shown root and holds no
    /// lane; the publication retires only rows still as judged and still in
    /// excess, and a step that picks none writes nothing.
    ///
    /// [`DbRoot::sweep_memos`]: worth_relational::DbRoot::sweep_memos
    pub fn retire_memos(
        &self,
        from: Option<MemoCursor>,
        limits: MemoSweepLimits,
        retained: u64,
        standing: impl Fn(&StoredCell) -> MemoStanding,
    ) -> Result<(MemoRetired, MemoSweep), Error> {
        let pass = admit::<RetireMemosOp>(&self.shared.admission)?;
        let root = self.root()?;
        let sweep = root.sweep_memos(from, limits, retained, standing)?;
        let mut retired = MemoRetired::default();
        if sweep.is_empty() {
            retired = root.retire_memos(&sweep)?.1;
        } else {
            let lanes = self.lanes(&[])?;
            self.publish_home(&pass, lanes, |root, _| {
                let (delta, decided) = root.retire_memos(&sweep)?;
                retired = decided;
                Ok::<_, Error>(delta.map(|delta| (delta, None)))
            })?
            .into_result()?;
        }
        Ok((retired, sweep))
    }

    /// Deletes history line `line` with its record and raises the
    /// truncation boundary to it, only while its retention group holds more than
    /// `retain` recorded lines as of the root the deletion publishes onto.
    /// A record whose branch is already gone is forgotten whatever the
    /// count, and counts as no line.
    pub fn retire_history_line(
        &self,
        line: BranchId,
        retain: usize,
    ) -> Result<LineRetirement, Error> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        let lanes = self.lanes(&[line])?;
        let mut answer = LineRetirement::Retired;
        self.publish_home(&pass, lanes, |root, _| {
            let mut records = Records::new(root);
            let mut recorded = records.lines()?;
            if !recorded.iter().any(|held| held.line() == line) {
                answer = LineRetirement::AlreadyGone;
                return Ok::<_, Error>(None);
            }
            let held = root.branches.contains_key(&line);
            // Each open gesture has its own retention budget. A temporary
            // fork must never evict a published line, even at capacity.
            let owners = super::git::gesture_owners(root, &recorded);
            recorded.retain(|item| {
                root.branches.contains_key(&item.line())
                    && owners.get(&item.line()) == owners.get(&line)
            });
            if held {
                if recorded.len() <= retain {
                    answer = LineRetirement::WithinRetention;
                    return Ok(None);
                }
                // A descendant still needs its parent to identify its gesture.
                if owners.contains_key(&line) && recorded.iter().any(|item| item.parent() == line) {
                    answer = LineRetirement::HasDescendants;
                    return Ok(None);
                }
                deletable(root, line)?;
                pass.clear(line, root.protection(line)?)?;
            }
            records.forget_line(line, true)?;
            let home = records.settled(Vec::new())?;
            let ops = held
                .then_some(RefOp::CloseRef { branch: line })
                .into_iter()
                .collect();
            let delta = RootDelta::transaction(ops, home);
            Ok(Some((delta, None)))
        })?
        .into_result()?;
        Ok(answer)
    }
}
