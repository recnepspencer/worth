//! The observation belongs to one asking write, not to an endpoint value.
//! The checked prefix keeps no pages alive and is never branch authority.
use super::{branch::Held, RecordedReads};
use crate::git::{CommitKind, CommitNode};
use crate::kernel::{
    checked_prefix, line_epoch, line_origin, line_owes, line_seals, line_step, line_verdict,
    line_write, LineEpoch, LineOrigin,
};
use crate::rows::aspect_key;
use crate::view::HistoryStep;
use crate::{AuthorityPosture, Error, ReadView, Reader, StandingVerdict, StoredCell};
use std::sync::Arc;
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, BranchId, CommitId, EntityId, HomeId, SchemaAspectId, Stamp};
use worth_value::{encode_column, Timestamp, Value};

impl StandingVerdict {
    /// Whether a case may cite this question under the reader's disclosure.
    pub fn citable(self, supplied: bool) -> bool {
        crate::kernel::citable(self, supplied)
    }
}

type Cell = (EntityId, SchemaAspectId);
type Fence = (BranchId, AuthorityPosture, Option<CommitId>);

/// One line as one reader is shown it under one authority. A prefix
/// checked under another key says nothing about this one.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LineKey {
    evidence: Cell,
    asked_on: CommitId,
    reader: Reader,
    fence: Fence,
}

/// What a finished walk found from the asking write through one commit.
/// It opens only the line it names, so its keeper decides nothing.
#[derive(Clone, Copy)]
pub struct CheckedPrefix {
    line: LineKey,
    asking: Stamp,
    through: CommitId,
    retired: bool,
}

impl CheckedPrefix {
    pub fn line(&self) -> LineKey {
        self.line
    }
}

/// What an inspection asks its home at one commit of the line: whether the
/// line's own reads, and each answer it was given, are still the recorded
/// ones there.
// v2-guard: plain-data
pub struct LineStep<'a> {
    pub reads: &'a RecordedReads,
    /// The commit the walk has come back to.
    pub at: ReadView,
    /// Compare the line's own reads with this newer commit.
    pub own: Option<ReadView>,
    /// Settle each answer the line was given again.
    pub given: bool,
}

/// What the answers a line was given rest on, all the way down, or `None`
/// once anything the step names differs from what was recorded.
pub type LineSettled = Option<Vec<Arc<RecordedReads>>>;

/// The immutable question and at most one expendable checked prefix.
/// No view, snapshot pin, branch state or clock sample survives in the hint.
#[derive(Clone)]
pub struct AnswerLine {
    home: HomeId,
    reader: Reader,
    asked_on: CommitId,
    branch: BranchId,
    evidence: Cell,
    reads: Arc<RecordedReads>,
    follows_head: bool,
    deadline: Option<Timestamp>,
    checked: Option<CheckedPrefix>,
}

impl AnswerLine {
    /// Write this basis to the dedicated evidence field in the asking
    /// action, even when the computed value is unchanged.
    pub fn evidence_stamp(&self) -> [u8; 32] {
        self.asked_on.to_bytes()
    }

    /// Earliest selected deadline, carried unchanged by the branch row.
    pub fn deadline(&self) -> Option<Timestamp> {
        self.deadline
    }

    fn matches_stamp(&self, cell: &StoredCell) -> Result<bool, Error> {
        let [Value::Bytes(bytes)] = cell.fields()? else {
            return Ok(false);
        };
        Ok(bytes.as_bytes() == encode_column(&self.evidence_stamp())?.as_bytes())
    }

    /// Identify the actual asking write, including what it observed.
    /// This identity never follows the head or the checked prefix.
    pub fn reference(&self) -> Result<([u8; 32], Option<Timestamp>), Error> {
        let checked = self
            .checked
            .as_ref()
            .ok_or(Error::StalePlan(crate::StalePlanReason::EvidenceChanged))?;
        if checked.retired {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        let mut hash = worth_id::Derivation::new(worth_id::Domain::ActionPlan)
            .framed(b"answer")
            .fixed(&self.home.to_bytes())
            .u64(self.branch.get())
            .u64(checked.asking.epoch().get().into())
            .u64(checked.asking.seq().get())
            .fixed(&self.evidence.0.to_le_bytes())
            .u64(self.evidence.1.get().into());
        for r in self.reads.recipes() {
            hash = hash
                .framed(r.name.as_bytes())
                .u64(r.version.into())
                .framed(r.output.0.as_bytes())
                .u64(r.output.1.into())
                .u64(r.schema);
        }
        let mut fields = Vec::new();
        for read in self.reads.reads() {
            read.encode(&mut fields)?;
        }
        Ok((
            hash.framed(encode_column(&fields)?.as_bytes()).finish(),
            self.deadline,
        ))
    }

    /// What the last finished inspection checked, for another handle on
    /// the same line to [`Self::resume`].
    pub fn checked(&self) -> Option<CheckedPrefix> {
        self.checked
    }

    /// Start the next inspection where `prefix` ends. One of another line,
    /// reader or authority is passed over, and the line walked in full.
    pub fn resume(&mut self, prefix: CheckedPrefix) {
        self.checked = Some(prefix);
    }
}

impl ReadView {
    /// Bind a complete reading to the branch field that will carry its evidence.
    pub fn record_answer_line(
        &self,
        evidence: Cell,
        reads: Arc<RecordedReads>,
        deadline_sources: &std::collections::BTreeSet<crate::MemoDeadline>,
    ) -> Result<AnswerLine, Error> {
        if self.is_candidate() {
            return Err(Error::ForeignView);
        }
        let deadlines = self.with_deadlines(None);
        deadlines.collect_deadlines(deadline_sources)?;
        Ok(self.resume_answer_line(
            evidence,
            reads,
            (self.branch(), self.commit()),
            deadlines.valid_until()?,
        ))
    }

    /// Rehydrate the recorded observation under this reader. Its stamp
    /// and origin still have to pass the ordinary history walk.
    pub fn resume_answer_line(
        &self,
        evidence: Cell,
        reads: Arc<RecordedReads>,
        (branch, asked_on): (BranchId, CommitId),
        deadline: Option<Timestamp>,
    ) -> AnswerLine {
        AnswerLine {
            home: self.root.home,
            reader: self.audience().into(),
            asked_on,
            branch,
            evidence,
            follows_head: reads.follow_head(&self.schema),
            reads,
            deadline,
            checked: None,
        }
    }

    /// Names `line` as this view discloses it. The head itself belongs to
    /// the name only where it can change how an older commit reads.
    pub fn line_key(&self, line: &AnswerLine) -> Result<LineKey, Error> {
        Ok(LineKey {
            evidence: line.evidence,
            asked_on: line.asked_on,
            reader: self.audience().into(),
            fence: (
                self.branch(),
                self.posture()?,
                line.follows_head.then_some(self.head.id),
            ),
        })
    }

    /// Check the exact retained line. Home supplies its authority clock and
    /// the memo owner settles each [`LineStep`] under this pin's fence.
    pub fn answer_standing<E: From<Error>>(
        &self,
        home: HomeId,
        line: &mut AnswerLine,
        work: &Work,
        now: impl FnOnce() -> Result<Timestamp, Error>,
        mut settle: impl FnMut(LineStep<'_>) -> Result<LineSettled, E>,
    ) -> Result<StandingVerdict, E> {
        work.checkpoint().map_err(Error::from)?;
        if self.is_candidate()
            || self.root.home != home
            || home != line.home
            || Reader::from(self.audience()) != line.reader
        {
            return Err(Error::ForeignView.into());
        }
        self.require_on_branch(worth_authz::Ability::Read)?;
        let key = self.line_key(line)?;
        let mut retired = None;
        if let Some((_, cell)) = self.visible_authored_field(line.evidence.0, line.evidence.1)?
            && line.matches_stamp(&cell)?
        {
            retired = self.walk_answer(line, &cell, key, work, &mut settle)?;
        }
        work.checkpoint().map_err(Error::from)?;
        let sample = now()?.unix_micros();
        if let Some((retired, asking)) = retired {
            line.checked = Some(CheckedPrefix {
                line: key,
                through: self.commit(),
                asking,
                retired,
            });
        }
        Ok(line_verdict(
            retired.is_some(),
            retired.is_some_and(|(changed, _)| changed),
            sample,
            line.deadline.map(|d| d.unix_micros()),
        ))
    }

    /// Whether this view still holds `line`, already walked in full through
    /// `from`: at that commit, or at the single commit after it whose writes
    /// must leave everything the question read alone.
    pub(crate) fn holds_onward(
        &self,
        line: &AnswerLine,
        from: CommitId,
        below: &[Arc<RecordedReads>],
    ) -> Result<bool, Error> {
        let stamped = match self.visible_authored_field(line.evidence.0, line.evidence.1)? {
            Some((_, cell)) => line.matches_stamp(&cell)?,
            None => false,
        };
        let mut history = self.history();
        if history.position() == Some(from) {
            return Ok(stamped);
        }
        let Some(step) = history.step()? else {
            return Ok(false);
        };
        let Some(before) = step.parent.as_ref().filter(|parent| parent.id == from) else {
            return Ok(false);
        };
        // The commit was metered as it sealed; its writer waits on nothing.
        let moved = before.relation_epoch != step.commit.relation_epoch;
        let below = Below::of(below);
        let own = Held::recording(&line.reads);
        let (direct, given) = step.crossed(self, before, &own, &below.routes, |_| Ok(()))?;
        let epoch = line_epoch(moved, line.reads.whole_relation() || below.whole);
        Ok(line_seals(stamped, direct || given, epoch))
    }

    fn walk_answer<E: From<Error>>(
        &self,
        line: &AnswerLine,
        cell: &StoredCell,
        key: LineKey,
        work: &Work,
        settle: &mut impl FnMut(LineStep<'_>) -> Result<LineSettled, E>,
    ) -> Result<Option<(bool, Stamp)>, E> {
        let mut history = self.history();
        let mut retired = false;
        let mut routes = None;
        // What the answers it was given rest on at the commit walked from.
        let mut below = (!line.reads.asked()).then(Below::default);
        while let Some(id) = history.position() {
            work.charge(1, ChargedBytes::ZERO).map_err(Error::from)?;
            if let Some(check) = &line.checked
                && let Some(joined) = checked_prefix(
                    id == check.through && key == check.line,
                    check.retired,
                    retired,
                )
            {
                return Ok(Some((joined, check.asking)));
            }
            if id == line.asked_on {
                break;
            }
            let Some(step) = history.step()? else { break };
            let Some(target) = &step.parent else { break };
            let (origin, source) = self.evidence_origin(&step, target, line, cell)?;
            let before = match origin {
                LineOrigin::Missing => break,
                LineOrigin::Source => {
                    let Some(source) = source else { break };
                    history.follow(source.clone());
                    source
                }
                LineOrigin::Asking | LineOrigin::Target => target.clone(),
            };
            // Logs describe the target edge. A target-only restamp or
            // even an empty log may change what the source observed.
            let moved = before.relation_epoch != step.commit.relation_epoch;
            let whole = line.reads.whole_relation();
            let newer = || self.historical_view(step.commit.clone());
            if !retired && line_epoch(moved, whole) != LineEpoch::Retire && below.is_none() {
                // The answers at the newest commit are the recorded ones, or
                // the line is retired wherever they changed.
                let found = settle(LineStep {
                    reads: &line.reads,
                    at: newer(),
                    own: None,
                    given: true,
                })?;
                below = found.map(|reads| Below::of(&reads));
                retired = line_step(retired, below.is_none());
            }
            // Adjacency read whole by any answer below is the line's too.
            let rests = |below: &Option<Below>| whole || below.as_ref().is_some_and(|b| b.whole);
            let epoch = line_epoch(moved, rests(&below));
            let source = origin == LineOrigin::Source;
            let (own, given) = if source || epoch != LineEpoch::Same || retired {
                (false, false)
            } else {
                let own = routes.get_or_insert_with(|| Held::recording(&line.reads));
                let given = below
                    .as_ref()
                    .ok_or(Error::StalePlan(crate::StalePlanReason::EvidenceChanged))?;
                step.crossed(self, &before, own, &given.routes, |rows| {
                    Ok(work.charge(rows, ChargedBytes::ZERO)?)
                })?
            };
            let own = line_owes(retired, epoch, source, own);
            let asked = line.reads.asked();
            let given = asked && line_owes(retired, epoch, source, given);
            let differs = if own || given {
                work.charge(usize_to_u64(line.reads.units()), ChargedBytes::ZERO)
                    .map_err(Error::from)?;
                let found = settle(LineStep {
                    reads: &line.reads,
                    at: self.historical_view(before),
                    own: own.then(newer),
                    given,
                })?;
                if given && let Some(reads) = &found {
                    below = Some(Below::of(reads));
                }
                found.is_none() || line_epoch(moved, rests(&below)) == LineEpoch::Retire
            } else {
                epoch == LineEpoch::Retire
            };
            retired = line_step(retired, differs);
            if origin == LineOrigin::Asking {
                let rows = &step.commit.snapshot.rows;
                let (entity, aspect) = line.evidence;
                let Some(at) = rows.placement(entity)? else {
                    break;
                };
                let Some(asking) = rows.get(&aspect_key(at, entity, aspect))? else {
                    break;
                };
                return Ok(Some((retired, asking.stamp())));
            }
        }
        Ok(None)
    }

    fn evidence_origin(
        &self,
        step: &HistoryStep,
        target: &CommitNode,
        line: &AnswerLine,
        cell: &StoredCell,
    ) -> Result<(LineOrigin, Option<Arc<CommitNode>>), Error> {
        let (entity, aspect) = line.evidence;
        let Some(at) = step.commit.snapshot.rows.placement(entity)? else {
            return Ok((LineOrigin::Missing, None));
        };
        let written = step
            .write(aspect_key(at, entity, aspect))
            .is_some_and(|w| w.present);
        let original = step.commit.kind == CommitKind::User && step.commit.branch == line.branch;
        let kept = written && holds(target, line.evidence, cell)?;
        let source = match step.commit.parents.as_slice() {
            [_, id] if written && !kept => Some(self.root.commit(*id)?),
            _ => None,
        };
        let imported = match &source {
            Some(node) => holds(node, line.evidence, cell)?,
            None => false,
        };
        Ok((
            line_origin(
                written,
                target.id == line.asked_on,
                original,
                kept,
                imported,
            ),
            source,
        ))
    }
}

/// What the answers a line was given rest on at one commit.
#[derive(Default)]
struct Below {
    routes: Held,
    whole: bool,
}

impl Below {
    fn of(reads: &[Arc<RecordedReads>]) -> Self {
        let mut result = Self::default();
        for read in reads {
            result.routes.include(read);
            result.whole |= read.whole_relation();
        }
        result
    }
}

impl HistoryStep {
    /// Bound scratch space independently of history length and check for
    /// cancellation between pages even for an unusually broad commit.
    fn crossed(
        &self,
        view: &ReadView,
        before: &CommitNode,
        routes: &Held,
        below: &Held,
        charge: impl Fn(u64) -> Result<(), Error>,
    ) -> Result<(bool, bool), Error> {
        let mut crossed = (false, false);
        let rows = (&before.snapshot.rows, &self.commit.snapshot.rows);
        for page in self.writes.chunks(64) {
            charge(usize_to_u64(page.len()))?;
            let mut changes = Vec::new();
            for w in page.iter().filter(|w| line_write(w.restamped)) {
                changes.push(crate::RowChange {
                    key: w.key,
                    before: rows.0.get(&w.key)?,
                    after: rows.1.get(&w.key)?.map(|row| row.cell().clone()),
                    phase: w.phase,
                });
            }
            let hits = routes.crossed(below, view.schema(), rows, &changes)?;
            crossed = crate::kernel::line_crossings(crossed, hits);
        }
        Ok(crossed)
    }
}

fn holds(node: &CommitNode, (entity, aspect): Cell, cell: &StoredCell) -> Result<bool, Error> {
    let rows = &node.snapshot.rows;
    let Some(at) = rows.placement(entity)? else {
        return Ok(false);
    };
    Ok(rows
        .get(&aspect_key(at, entity, aspect))?
        .is_some_and(|atom| atom.cell() == cell))
}

impl crate::Tx {
    /// Bind an ask or a checked reliance to this attempt's exact parent.
    /// Even a later derived write must pass the final candidate check. That
    /// covers `below` too, all that the answers the line was given rest on
    /// at the parent.
    pub fn require_answer_line(&mut self, line: AnswerLine, below: Vec<Arc<RecordedReads>>) {
        self.fence_parent();
        if let Some(end) = line.deadline {
            self.require_before(end);
        }
        let below = Below::of(&below);
        let own = Held::recording(&line.reads);
        self.answer_checks.push(Arc::new(move |tx, snapshot, work| {
            let changes = tx.rows.changes()?;
            let moved = !crate::commit::keeps_epoch(&tx.schema, &changes);
            let rows = &snapshot.rows;
            let (row, aspect) = line.evidence;
            let stamped = match rows.placement(row)? {
                Some(at) => match rows.get(&aspect_key(at, row, aspect))? {
                    Some(atom) => line.matches_stamp(atom.cell())?,
                    None => false,
                },
                None => false,
            };
            let whole_relation = line.reads.whole_relation() || below.whole;
            let mut crossed = false;
            for page in changes.chunks(64) {
                work.charge(usize_to_u64(page.len()), ChargedBytes::ZERO)?;
                let (direct, given) =
                    own.crossed(&below.routes, &tx.schema, (tx.rows.base(), rows), page)?;
                crossed |= direct || given;
            }
            if !line_seals(stamped, crossed, line_epoch(moved, whole_relation)) {
                return Err(Error::AskedThenChanged);
            }
            Ok(())
        }));
    }
}
