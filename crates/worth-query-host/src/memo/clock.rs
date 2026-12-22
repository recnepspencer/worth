//! The versions each audience follows from commit to commit, and those of
//! the commit pairs its cached answers were validated across. Versions
//! advance by the disclosed cells that differ, so an edit of one row leaves
//! every other row's version where it was, however much one commit changed.
//! Only when the previous commit cannot be diffed against (it left the
//! branch, or another posture would disclose it) does every version restart
//! at the new commit: a counted, correct fallback.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{BranchId, CommitId};

use super::versions::{Changes, Versions, CELLS_KEPT};
use crate::Error;

/// How many commits' versions one audience keeps.
const COMMITS_KEPT: usize = 64;
/// How many audiences the clock follows.
const AUDIENCES_KEPT: usize = 256;
/// How many commit pairs the clock keeps compared.
const PAIRS_KEPT: usize = 64;

/// One audience's versions: the latest commit it advanced to, and the
/// versions of the commits it saw most recently.
#[derive(Default)]
struct Line {
    latest: Option<CommitId>,
    seen: BTreeMap<CommitId, (u64, Arc<Versions>)>,
    used: u64,
}

/// One audience: a disclosure posture's bytes, the branch it reads, and
/// the relation epoch of the commit read. The posture names the head's
/// edges, but a historical commit is disclosed through its own edges too,
/// so two commits under one posture differ by their rows' changes alone
/// only when they share an epoch; versions never advance across epochs.
/// The final component isolates an owner-scoped relation. Its clock
/// advances only on those readings, including across intervening row reads.
pub(crate) type Audience = (
    [u8; 32],
    BranchId,
    CommitId,
    Option<(&'static str, Option<&'static [worth_query_decl::FieldId]>)>,
);

/// The versions of every audience the home's memo followed recently.
#[derive(Default)]
pub(crate) struct FootprintClock {
    lines: BTreeMap<Audience, Line>,
    pairs: BTreeMap<(Audience, CommitId, CommitId), (u64, Arc<Versions>)>,
    tick: u64,
    restarts: u64,
}

/// The disclosed cells that differ between a previous commit and the one
/// asked about; `None` when the two cannot be compared.
pub(crate) type ChangedSince<'d> = &'d mut dyn FnMut(CommitId) -> Result<Option<Changes>, Error>;

impl FootprintClock {
    /// The versions `audience` sees at `commit`, advanced from the latest
    /// commit it saw by what `changed_since` reports.
    pub(crate) fn at(
        &mut self,
        audience: Audience,
        commit: CommitId,
        changed_since: ChangedSince<'_>,
    ) -> Result<Arc<Versions>, Error> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let line = self.lines.entry(audience).or_default();
        line.used = tick;
        if let Some((used, versions)) = line.seen.get_mut(&commit) {
            *used = tick;
            return Ok(versions.clone());
        }
        let previous = (line.latest)
            .and_then(|latest| line.seen.get(&latest).map(|(_, v)| (latest, v.clone())));
        let versions = Arc::new(match previous {
            None => Versions::fresh(commit),
            Some((latest, versions)) => match changed_since(latest)? {
                Some(changed) => versions.advanced(commit, &changed),
                None => {
                    self.restarts += 1;
                    Versions::fresh(commit)
                }
            },
        });
        line.latest = Some(commit);
        line.seen.insert(commit, (tick, versions.clone()));
        if line.seen.len() > COMMITS_KEPT {
            let oldest = line.seen.iter().min_by_key(|(_, (used, _))| *used);
            if let Some(oldest) = oldest.map(|(commit, _)| *commit) {
                line.seen.remove(&oldest);
            }
        }
        self.retire_audiences();
        Ok(versions)
    }

    /// The versions at `to` of the cells an answer computed at `from` read:
    /// one still at `from` discloses what it did. Answers computed at one
    /// commit share the comparison, so validating them all diffs once.
    /// `None` when `changed_since` cannot compare the two.
    pub(crate) fn between(
        &mut self,
        audience: Audience,
        (from, to): (CommitId, CommitId),
        changed_since: ChangedSince<'_>,
    ) -> Result<Option<Arc<Versions>>, Error> {
        self.tick = self.tick.saturating_add(1);
        if let Some((used, versions)) = self.pairs.get_mut(&(audience, from, to)) {
            *used = self.tick;
            return Ok(Some(versions.clone()));
        }
        let Some(changed) = changed_since(from)? else {
            return Ok(None);
        };
        let versions = Arc::new(Versions::fresh(from).advanced(to, &changed));
        let mut held = versions.held();
        for (_, versions) in self.pairs.values() {
            held += versions.held();
        }
        while self.pairs.len() >= PAIRS_KEPT || held > CELLS_KEPT {
            let oldest = self.pairs.iter().min_by_key(|(_, (used, _))| *used);
            let Some(oldest) = oldest.map(|(pair, _)| *pair) else {
                break;
            };
            if let Some((_, retired)) = self.pairs.remove(&oldest) {
                held -= retired.held();
            }
        }
        self.pairs
            .insert((audience, from, to), (self.tick, versions.clone()));
        Ok(Some(versions))
    }

    /// How many times an audience's versions restarted because its
    /// previous commit could not be diffed against.
    pub(crate) fn restarts(&self) -> u64 {
        self.restarts
    }

    /// Lets go of the audiences used least recently past the bound.
    fn retire_audiences(&mut self) {
        while self.lines.len() > AUDIENCES_KEPT {
            let oldest = self.lines.iter().min_by_key(|(_, line)| line.used);
            match oldest.map(|(audience, _)| *audience) {
                Some(audience) => drop(self.lines.remove(&audience)),
                None => break,
            }
        }
    }
}
