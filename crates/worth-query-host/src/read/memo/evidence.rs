//! What an answer was computed or validated from: the disclosure it was
//! read under, the dependencies it carries and the views that release it.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::Rights;
use worth_home::ReleaseFence;
use worth_id::{CommitId, EntityId, ScopeKey};
use worth_query_decl::ProducerDecl;
use worth_relational::{ReadView, ReadingKey};

use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::stored::{Demand, Input};
use crate::memo::{Cached, Demands, Witness};
use crate::Error;

#[derive(Default)]
pub(super) struct Evidence {
    pub(super) session: worth_relational::ReadSession,
    pub(super) completed: Option<Arc<worth_relational::RecordedReads>>,
    pub(super) witnesses: Arc<BTreeSet<Witness>>,
    witness_units: usize,
    pub(super) deadline_rows: Arc<BTreeSet<EntityId>>,
    /// Direct causal inputs, recorded only while the call is traced.
    pub(super) inputs: Arc<BTreeSet<Input>>,
    /// The finished reading itself, and what it demanded.
    pub(super) demand: Option<Demand>,
    demands: Arc<BTreeSet<Demand>>,
    pub(super) recording: crate::memo::Recording,
    pub(super) views: Vec<Arc<ReadView>>,
    pub(super) cached: Vec<Arc<ReadView>>,
    pub(super) incomplete: bool,
    pub(super) pending: super::publication::Pending,
}

impl Evidence {
    pub(super) fn account(&mut self, pinned: &Pinned) {
        let total = self.session.units()
            + self.witness_units
            + self.deadline_rows.len()
            + Input::units(self.inputs.len())
            + Demand::units(self.demands.len());
        if !self.incomplete && !self.recording.resize(&pinned.core.memo, total) {
            self.incomplete = true;
            self.session = Default::default();
            self.witnesses = Default::default();
            self.deadline_rows = Default::default();
            self.inputs = Default::default();
            self.demands = Default::default();
            self.recording = Default::default();
        }
    }
    pub(super) fn observe(&mut self, pinned: &Pinned, read: worth_relational::RecordedRead) {
        if !pinned.records() || self.incomplete {
            return;
        }
        self.session.observe(read);
        self.account(pinned);
    }
    pub(super) fn input(&mut self, pinned: &Pinned, input: Input) {
        if !pinned.records() || self.incomplete {
            return;
        }
        if Arc::make_mut(&mut self.inputs).insert(input) {
            self.account(pinned);
        }
    }
    /// Lets go of everything still to be published. A parent that lost a save
    /// this way could be saved only without it, so it never is.
    pub(super) fn abandon(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        self.incomplete |= !pending.saves.is_empty();
        self.demand = None;
    }
    /// What this demand leaves its parent. A named `output` stands for
    /// everything it was computed from.
    pub(super) fn demanded(
        mut self,
        decl: ProducerDecl,
        output: Option<(EntityId, usize)>,
    ) -> Self {
        self.incomplete |=
            decl.requires_fresh_occurrence() || (self.views.is_empty() && self.cached.is_empty());
        if let Some((id, index)) = output {
            self.inputs = Arc::new(BTreeSet::from([Input::Child(id, index)]));
        }
        if let Some(demand) = self.demand {
            self.demands = Arc::new(BTreeSet::from([demand]));
        }
        self
    }
    pub(super) fn witness(&mut self, pinned: &Pinned, witness: Witness) {
        if self.incomplete {
            return;
        }
        let units = witness.units();
        if Arc::make_mut(&mut self.witnesses).insert(witness) {
            self.witness_units += units;
            self.account(pinned);
        }
    }
    pub(super) fn merge(&mut self, pinned: &Pinned, demand: Self) {
        self.incomplete |= demand.incomplete;
        self.pending.merge(demand.pending);
        self.cached.extend(demand.cached);
        self.views.extend(demand.views);
        if self.incomplete || !pinned.records() {
            return;
        }
        if let Some(reads) = demand.completed {
            self.session.include(&reads);
        } else {
            self.session.include(&demand.session.finish());
        }
        drop(demand.recording);
        if !demand.deadline_rows.is_empty() {
            Arc::make_mut(&mut self.deadline_rows).extend(demand.deadline_rows.iter().copied());
        }
        if !demand.inputs.is_empty() {
            Arc::make_mut(&mut self.inputs).extend(demand.inputs.iter().copied());
        }
        if !demand.demands.is_empty() {
            Arc::make_mut(&mut self.demands).extend(demand.demands.iter().copied());
        }
        self.account(pinned);
        for witness in demand.witnesses.iter().cloned() {
            self.witness(pinned, witness);
        }
    }
    /// Replay only the returned answer. Its row identities survive changes
    /// to unprojected deadlines and to the display's sample.
    pub(super) fn hit(&mut self, cached: &Cached, view: Arc<ReadView>) -> Result<(), Error> {
        view.collect_selected(cached.deadline_rows.iter().copied())?;
        cached.reads.collect_output_deadlines(&view)?;
        self.completed = Some(cached.reads.clone());
        self.witnesses = cached.witnesses.clone();
        self.deadline_rows = cached.deadline_rows.clone();
        self.inputs = cached.inputs.clone();
        self.demand = Some(cached.demand);
        self.cached.push(view);
        Ok(())
    }
    pub(super) fn computed(
        &mut self,
        pinned: &Pinned,
        own: Vec<Arc<ReadView>>,
    ) -> Result<(), Error> {
        for view in &own {
            self.incomplete |= head_decides(view);
            if !self.incomplete {
                let rows = view.take_deadline_rows()?;
                if !rows.is_empty() {
                    Arc::make_mut(&mut self.deadline_rows).extend(rows);
                    self.account(pinned);
                }
            }
            for (entity, scope, needed) in view.witnesses_read() {
                self.witness(
                    pinned,
                    Witness {
                        entity,
                        scope,
                        needed: needed.stored(),
                    },
                );
            }
        }
        self.views.extend(own);
        Ok(())
    }

    /// The finished reading that answered `value`, unless it took in more
    /// than one reading may.
    pub(super) fn complete(
        &mut self,
        pinned: &Pinned,
        value: worth_value::Value,
        demand: Demand,
        (from, publication): (CommitId, Option<u64>),
    ) -> Result<Option<Arc<Cached>>, Error> {
        let cached = Cached {
            direct: None,
            identity: Default::default(),
            outside: Default::default(),
            publication,
            from,
            value: Arc::new(value),
            reads: Arc::new(std::mem::take(&mut self.session).finish()),
            witnesses: self.witnesses.clone(),
            deadline_rows: self.deadline_rows.clone(),
            inputs: self.inputs.clone(),
            demand,
            demands: Demands::Named(self.demands.clone()),
        };
        self.demand = Some(demand);
        self.completed = Some(cached.reads.clone());
        if cached.units() > pinned.core.config.engine.memo_policy().max_reading_units() {
            self.incomplete = true;
            pinned.core.readings.lock()?.not_admitted += 1;
            return Ok(None);
        }
        Ok(Some(Arc::new(cached)))
    }

    /// A preview releases every observation itself, once, at its end.
    pub(super) fn release(&self, pinned: &Pinned) -> Result<(), Error> {
        if pinned.is_attempt() {
            return Ok(());
        }
        let observed: Vec<_> = self.views.iter().map(Arc::as_ref).collect();
        let cached: Vec<_> = self.cached.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Memo {
            observed: &observed,
            cached: &cached,
        };
        pinned.core.release_after(fence, None, || Ok(()))
    }
}

/// Whether a head other than the commit `view` reads decides which settled
/// rows it shows: it may show others under the next.
fn head_decides(view: &ReadView) -> bool {
    !view.at_head() && view.settles_rows()
}

/// The posture and view one reading is answered under.
#[derive(Clone)]
pub(super) struct MemoDisclosure {
    pub(super) posture: DisclosureFingerprint,
    pub(super) view: Arc<ReadView>,
}

impl MemoDisclosure {
    pub(super) fn capture(pinned: &Pinned) -> Result<Self, Error> {
        let (posture, view) = pinned.disclosed()?;
        Ok(Self { posture, view })
    }

    pub(super) fn key(&self, identity: [u8; 32]) -> ReadingKey {
        ReadingKey::new(identity, self.posture.bytes(), &self.view)
    }

    /// An answer found valid here may leave out a row that only the head
    /// hides, so it must not be stored as an answer at this commit.
    pub(super) fn fenced_by_another(&self) -> bool {
        head_decides(&self.view)
    }

    pub(super) fn same_view(&self, other: &Self) -> bool {
        self.posture == other.posture && Arc::ptr_eq(&self.view, &other.view)
    }

    /// The commit whose rows these are. A merge candidate carries the id of
    /// the target head it replaces, so here it is named apart: nothing
    /// published at that head was computed on these rows.
    pub(super) fn commit(&self) -> CommitId {
        if self.view.is_candidate() {
            CommitId::from_bytes([u8::MAX; 32])
        } else {
            self.view.commit()
        }
    }

    /// The view to release `cached` through: this disclosure's, relying on
    /// every witness the answer read. `None` once the reader may no longer
    /// read one, which an unchanged posture does not tell.
    pub(super) fn relying(
        &self,
        pinned: &Pinned,
        cached: &Cached,
    ) -> Result<Option<Arc<ReadView>>, Error> {
        let read = witnesses(
            (cached.witnesses.iter()).map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..]))),
        );
        let Some(read) = read else {
            return Ok(None);
        };
        if read.is_empty() {
            return Ok(Some(self.view.clone()));
        }
        // An attempt is one answer: its preview releases the shared view.
        let view = match pinned.is_attempt() {
            true => self.view.clone(),
            false => self.view.for_answer(),
        };
        if !view.rely_on_witnesses(read)? {
            return Ok(None);
        }
        let released = pinned.is_attempt() || hands_over(pinned, &view)?;
        Ok(released.then_some(view))
    }

    /// Whether an answer under this disclosure may be handed over now. The
    /// preview releases an attempt's answers itself, once, at its end.
    pub(super) fn current(&self, pinned: &Pinned) -> Result<bool, Error> {
        if pinned.is_attempt() {
            return Ok(self.same_view(&Self::capture(pinned)?));
        }
        Ok(hands_over(pinned, &self.view)? && self.same_view(&Self::capture(pinned)?))
    }
}

/// Whether what a memo answers through `view` may be handed over now.
fn hands_over(pinned: &Pinned, view: &ReadView) -> Result<bool, Error> {
    let fence = ReleaseFence::Memo {
        observed: &[],
        cached: &[view],
    };
    match pinned.core.release_after(fence, None, || Ok(())) {
        Ok(()) => Ok(true),
        Err(Error::ReleaseUnavailable) => Ok(false),
        Err(failed) => Err(failed),
    }
}

/// Reconstruct exactly the same authorization obligations for reuse and inspection.
pub(super) fn witnesses<'a>(
    read: impl Iterator<Item = (EntityId, ScopeKey, (u64, &'a [u64]))>,
) -> Option<Vec<(EntityId, ScopeKey, Rights)>> {
    read.map(|(entity, scope, (builtin, domain))| {
        let needed = Rights::from_stored(builtin, domain.iter().copied())?;
        Some((entity, scope, needed))
    })
    .collect()
}
