//! A draft can reuse the work of a merge preview or a gesture settled
//! over the same parent. The earlier settlement decides nothing. The later draft settles,
//! is checked and is fenced as if this one never ran, and only skips a
//! producer whose reads all hold.
use std::sync::Arc;

use super::settle::Settlement;
use super::{Advancing, SnapshotPins, Tx};
use crate::derived::{BranchDerived, DerivedState, Gesture, Rehearsed};
use crate::git::BranchRef;
use crate::lifecycle::Transition;
use crate::rows::RowSpace;
use crate::schema::Schema;
use crate::{Error, Reader};

#[derive(Clone)]
pub struct Rehearsal {
    identity: RehearsalIdentity,
    /// Rows it gave birth to take their identities from this, and a reader
    /// of such a row is found by them.
    nonce: super::TxNonce,
    examined: u64,
    opening_reads: usize,
    settled: Arc<Rehearsed>,
}

/// What a draft settles for, and for whom. An answer rests on rows, on the
/// producers that were installed, and on what the operation wrote: only a
/// draft of the same open home, program, reader, head and operation may take
/// one up. Fixed when the settlement is made; whatever a draft changes about
/// itself later, it is compared whole.
#[derive(Clone)]
struct RehearsalIdentity {
    /// The open home and its program, compared as instances. Another home
    /// may repeat every identifier of this one.
    home: Arc<SnapshotPins>,
    program: Schema,
    reader: Option<Reader>,
    /// Another head, or the same one after a rewind, shares nothing with it.
    opening_head: BranchRef,
    transition: Transition,
    advancing: Advancing,
}

impl RehearsalIdentity {
    fn of(tx: &Tx) -> Self {
        Self {
            home: tx.held.1.registry().clone(),
            program: tx.schema.clone(),
            reader: tx.settles_for(),
            opening_head: tx.reference,
            transition: tx.transition,
            advancing: tx.advancing,
        }
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.home, &other.home)
            && self.program.is(&other.program)
            && self.reader == other.reader
            && self.opening_head == other.opening_head
            && self.transition == other.transition
            && self.advancing == other.advancing
    }
}

/// What one draft shares with the other drafts of its operation. Only this
/// module can tell its parts apart. A nonce that is not the draft's own is
/// read from the settlement it came with, so neither is ever held alone.
#[derive(Clone)]
pub(super) struct Rehearsing {
    /// The nonce this draft was opened with, or the draft it goes on with.
    own: super::TxNonce,
    /// Whom trusted work settles for. A draft whose reads are disclosed to
    /// somebody settles for them, and binds no one here.
    bound: Option<Reader>,
    /// Offered, then what this draft itself settled.
    earlier: Option<Rehearsal>,
}

impl Rehearsing {
    pub(super) fn opened(nonce: super::TxNonce) -> Self {
        Self {
            own: nonce,
            bound: None,
            earlier: None,
        }
    }

    /// The same draft, before anything was settled for it.
    pub(super) fn reopened(&self) -> Self {
        Self {
            earlier: None,
            ..self.clone()
        }
    }

    pub(super) fn operation(&self) -> &super::TxNonce {
        self.earlier
            .as_ref()
            .map_or(&self.own, |earlier| &earlier.nonce)
    }
}

impl Rehearsal {
    pub(super) fn of(tx: &Tx, settlement: Settlement) -> Self {
        let Settlement {
            state,
            materialized: (_, rows, _),
            opening,
            attempt,
            ..
        } = settlement;
        attempt.keep();
        Self {
            identity: RehearsalIdentity::of(tx),
            nonce: tx.rehearsing.operation().clone(),
            examined: state.examined(),
            opening_reads: opening.named(),
            settled: Arc::new(Rehearsed::new(state, rows, opening)),
        }
    }

    /// Whether `tx` is a later draft of what this one settled.
    pub(super) fn continues(&self, tx: &Tx) -> bool {
        self.identity.is(&RehearsalIdentity::of(tx))
    }

    /// The head it was settled on.
    pub fn reference(&self) -> &BranchRef {
        &self.identity.opening_head
    }

    /// Whom it was settled for: `None` for the trusted system.
    pub fn reader(&self) -> Option<Reader> {
        self.identity.reader
    }

    /// Times settling it went through the reads of an earlier answer.
    pub fn examined(&self) -> u64 {
        self.examined
    }

    /// Rows and ranges of the opening head kept beside the graph, for the
    /// answers that rest on them.
    pub fn opening_reads(&self) -> usize {
        self.opening_reads
    }

    /// Offers its answers to `state`.
    pub(super) fn offer(
        &self,
        state: &mut crate::derived::DerivedState,
        now: &RowSpace,
    ) -> Result<(), Error> {
        state.offer(self.settled.clone(), now)
    }
}

impl Tx {
    /// Offers this transaction what an earlier draft of it settled. Refused,
    /// with no effect, unless both were begun in one open home, on one head,
    /// for one reader and one operation, or if this transaction has already
    /// named rows under a nonce the settlement does not share.
    pub fn offer(&mut self, rehearsal: Rehearsal) -> bool {
        let unnamed = !self.has_births() || self.rehearsing.operation().same(&rehearsal.nonce);
        let offered = unnamed && rehearsal.continues(self);
        if offered {
            self.rehearsing.earlier = Some(rehearsal);
        }
        offered
    }

    /// Whom it settles for: those its reads are disclosed to, or whom the
    /// trusted system bound. `None` is the trusted system itself.
    fn settles_for(&self) -> Option<Reader> {
        let disclosed = self.authority.disclosure_audience();
        disclosed.map(Reader::from).or(self.rehearsing.bound)
    }

    /// Settles for `reader` from here on. Refused for a draft that was begun
    /// for somebody else.
    pub fn settle_for(&mut self, reader: Option<Reader>) -> Result<(), Error> {
        if self.settles_for() == reader {
            return Ok(());
        }
        if self.authority.disclosure_audience().is_some() {
            return Err(Error::Schema("a reader's draft settles for no other"));
        }
        self.give_up_rehearsal()?;
        self.rehearsing.bound = reader;
        Ok(())
    }

    /// Makes this the draft of another operation, unless it already is one.
    /// Refused once it holds rows named as an earlier draft named them: they
    /// belong to the operation it leaves.
    pub fn set_advance(&mut self, advancing: Advancing) -> Result<(), Error> {
        if self.advancing != advancing {
            self.give_up_rehearsal()?;
            self.advancing = advancing;
        }
        Ok(())
    }

    /// Whether it has named a row by its nonce.
    fn has_births(&self) -> bool {
        !self.created.is_empty()
    }

    /// Whether rows of it are named by a nonce that is not its own. They
    /// stand only beside the settlement that nonce came with.
    fn named_on_loan(&self) -> bool {
        self.has_births() && !self.rehearsing.operation().same(&self.rehearsing.own)
    }

    fn give_up_rehearsal(&mut self) -> Result<(), Error> {
        if self.named_on_loan() {
            return Err(Error::MergePlanChanged);
        }
        self.rehearsing.earlier = None;
        Ok(())
    }

    /// Goes on with the operation of `old`: under its own nonce, and with its
    /// settlement if that answers for this draft too, as this draft was begun
    /// and for whom. Refused, with no effect, if it does not and rows of
    /// `old` are named by the nonce that came with it.
    pub(super) fn carry_operation(&mut self, old: &Self) -> Result<(), Error> {
        let next = RehearsalIdentity {
            advancing: old.advancing,
            ..RehearsalIdentity::of(self)
        };
        let earlier = old.rehearsing.earlier.as_ref();
        let earlier = earlier.filter(|earlier| earlier.identity.is(&next));
        if earlier.is_none() && old.named_on_loan() {
            return Err(Error::MergePlanChanged);
        }
        self.advancing = old.advancing;
        self.rehearsing.own = old.rehearsing.own.clone();
        self.rehearsing.earlier = earlier.cloned();
        Ok(())
    }

    /// The one way to an earlier settlement: it answers for this draft as it
    /// now is, or it goes, and its nonce with it.
    pub(super) fn standing_rehearsal(&mut self) -> Result<Option<Rehearsal>, Error> {
        let earlier = self.rehearsing.earlier.as_ref();
        if earlier.is_some_and(|earlier| !earlier.continues(self)) {
            self.give_up_rehearsal()?;
        }
        Ok(self.rehearsing.earlier.clone())
    }

    /// What settling this transaction unsealed worked out.
    pub fn rehearsal(&self) -> Option<&Rehearsal> {
        self.rehearsing.earlier.as_ref()
    }

    pub(super) fn rehearsed(
        &mut self,
        settlement: Settlement,
        work: &worth_exec::Work,
    ) -> Result<(), Error> {
        self.disputes = settlement.disputes(self, work)?;
        self.rehearsing.earlier = Some(Rehearsal::of(self, settlement));
        Ok(())
    }

    pub(super) fn nonce(&self) -> u64 {
        self.rehearsing.operation().sequence
    }
}

impl Tx {
    /// Bind the first frame to its program and audience. Every later frame
    /// and the adoption must still have the same parent (even across undo),
    /// program and disclosure posture. Losing the proof ends reuse for this
    /// gesture, since the final head may include answers from any frame.
    fn gesture_head(
        &self,
        parent: &BranchRef,
        gesture: &BranchRef,
    ) -> Result<Option<(&BranchDerived, Arc<Gesture>)>, Error> {
        if parent.gesture != Some(gesture.id)
            || gesture.gesture_of != Some(parent.id)
            || self.previewer.is_some()
            || self.rehearsing.bound.is_some()
        {
            return Ok(None);
        }
        let Some(head) = self
            .base
            .derived
            .entry(gesture.id)
            .filter(|head| head.head() == gesture.head && !head.deferred)
        else {
            return Ok(None);
        };
        let Some(mut proof) = head.gesture.clone() else {
            return Ok(None);
        };
        if proof.base != (parent.head, parent.movement_generation) {
            return Ok(None);
        }
        let posture = self.gesture_posture(parent.id, gesture.id)?;
        match &proof.program {
            Some(program) if program.is(&self.schema) && proof.posture == posture => {}
            None if self.transition == Transition::Commit => {
                let first = Arc::make_mut(&mut proof);
                first.program = Some(self.schema.clone());
                first.posture = posture;
            }
            Some(_) | None => return Ok(None),
        }
        Ok(Some((head, proof)))
    }

    pub(super) fn gesture_evidence(
        &self,
        settled: Option<&Settlement>,
    ) -> Result<Option<Arc<Gesture>>, Error> {
        let Some(parent) = self.reference.gesture_of else {
            return Ok(None);
        };
        if self.transition != Transition::Commit {
            return Ok(None);
        }
        let Some((_, mut proof)) =
            self.gesture_head(self.base.reference(parent)?, &self.reference)?
        else {
            return Ok(None);
        };
        if let Some(settled) = settled {
            Arc::make_mut(&mut proof).record_frame(&settled.state, &settled.opening);
        }
        Ok(Some(proof))
    }

    pub(super) fn offer_gesture(
        &self,
        state: &mut DerivedState,
        now: &RowSpace,
    ) -> Result<(), Error> {
        let Some((gesture, from)) = self.advancing.adopts else {
            return Ok(());
        };
        let source = self.base.reference(gesture)?;
        if self.transition == Transition::AdoptGesture
            && source.head == from
            && let Some((head, proof)) = self.gesture_head(&self.reference, source)?
        {
            let rows = &self.base.graph.get(from)?.snapshot.rows;
            head.offer_gesture(&proof, rows, state, now)?;
        }
        Ok(())
    }
}
