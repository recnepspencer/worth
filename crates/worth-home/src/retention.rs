//! Retiring history lines. Retention lists the lines before it deletes
//! any, so two passes can each spare the line the other deletes. The
//! deletion therefore counts the lines again under the writer lock it
//! publishes under, and whichever pass comes second finds nothing to do.

use worth_id::BranchId;

use super::noted::deletable;
use super::record_edit::Records;
use super::Home;
use crate::Error;
use worth_relational::{admit, DeleteBranchOp, RootDelta};

/// What became of a line retention asked to retire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineRetirement {
    /// The line is gone and its record says it was truncated.
    Retired,
    /// No record names the line: another pass retired it first.
    AlreadyGone,
    /// The home holds no more lines than it was asked to retain.
    WithinRetention,
}

impl Home {
    /// Deletes history line `line` with its record and raises the
    /// truncation boundary to it, only while the home holds more than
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
            recorded.retain(|held| root.branches.contains_key(&held.line()));
            if held {
                if recorded.len() <= retain {
                    answer = LineRetirement::WithinRetention;
                    return Ok(None);
                }
                deletable(root, line)?;
                pass.clear(line, root.protection(line)?)?;
            }
            records.forget_line(line, true)?;
            let home = records.settled(Vec::new())?;
            let delta = if held {
                RootDelta::Delete { branch: line, home }
            } else {
                RootDelta::Home {
                    writes: home,
                    effects: Vec::new(),
                }
            };
            Ok(Some((delta, None)))
        })?
        .into_result()?;
        Ok(answer)
    }
}
