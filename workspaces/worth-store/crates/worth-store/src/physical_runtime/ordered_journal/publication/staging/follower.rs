//! An entry that follows a lead entry in the same WAL member.
//!
//! An owner offers a follower in the scope of one synchronous lead publication.
//! When the lead publishes through [`ServingPhysicalRuntime::publish_led`],
//! the follower sees the lead's position and payload digest and supplies the
//! entries that must commit with it, or refuses the lead before any effect.
//! The follower is settled exactly once with what became of its entries.
use super::super::super::*;
use super::StagedJournalEntry;
use crate::physical_runtime::RuntimeIdentity;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// The lead entry a follower answers, framed but not yet written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedJournalLead {
    pub journal: OrderedJournalName,
    pub position: u64,
    pub payload_sha256: [u8; 32],
    /// The lead owner's own identity and digest of the entry, opaque to Store.
    pub owner_identity: u64,
    pub owner_digest: [u8; 32],
}

/// A follower's refusal: the lead must not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedJournalFollowerRefusal {
    pub detail: String,
}

/// What became of a follower's entries.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderedJournalFollowerFate {
    /// Durable with the lead: each entry's real receipt, in supplied order.
    Committed(Vec<(OrderedJournalName, OrderedJournalEntry)>),
    /// The entries were not written; the lead was (or was not) written alone.
    /// The owner publishes them through its ordinary path.
    Declined,
    /// The lead and its entries were proven to have had no effect.
    ProvenNoEffect,
    /// The member's fate is unknown until recovery.
    Unresolved,
}

/// Entries that commit with a lead entry. Called under the Home journal
/// writer: implementations must not publish ordered journals themselves.
pub trait OrderedJournalFollower: Send + Sync {
    /// Whether the lead must refuse if the complete bundle cannot publish.
    fn is_mandatory(&self) -> bool {
        false
    }

    fn follow(
        &self,
        lead: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal>;
    fn settle(&self, fate: OrderedJournalFollowerFate);
}

struct FollowerSlot {
    runtime: RuntimeIdentity,
    lead: OrderedJournalName,
    mandatory: bool,
    follower: RefCell<Option<Arc<dyn OrderedJournalFollower>>>,
}

thread_local! {
    static FOLLOWER_SCOPES: RefCell<Vec<Rc<FollowerSlot>>> = const { RefCell::new(Vec::new()) };
}

/// An offer for one led publication on the current call thread. Dropping the
/// scope withdraws an unused offer, including during unwinding.
#[must_use]
pub struct OrderedJournalFollowerScope(Rc<FollowerSlot>);

impl Drop for OrderedJournalFollowerScope {
    fn drop(&mut self) {
        let _ = FOLLOWER_SCOPES.try_with(|scopes| {
            scopes
                .borrow_mut()
                .retain(|slot| !Rc::ptr_eq(slot, &self.0));
        });
    }
}

impl ServingPhysicalRuntime {
    /// Offers a follower to one led publication in this scope. Other Homes
    /// and threads have independent scopes. An inner scope shadows an outer
    /// optional offer for the same Home and lead journal. Shadowing a mandatory
    /// offer refuses publication.
    pub fn scope_journal_follower(
        &self,
        lead: OrderedJournalName,
        follower: Arc<dyn OrderedJournalFollower>,
    ) -> OrderedJournalFollowerScope {
        let slot = Rc::new(FollowerSlot {
            runtime: self.runtime_identity(),
            lead,
            mandatory: follower.is_mandatory(),
            follower: RefCell::new(Some(follower)),
        });
        FOLLOWER_SCOPES.with(|scopes| scopes.borrow_mut().push(slot.clone()));
        OrderedJournalFollowerScope(slot)
    }

    /// Whether the current thread's publication must use the led writer.
    /// A used or shadowed mandatory offer still requires that writer to refuse.
    pub fn requires_journal_follower(&self, lead: OrderedJournalName) -> bool {
        FOLLOWER_SCOPES.with(|scopes| {
            scopes.borrow().iter().any(|slot| {
                slot.runtime == self.runtime_identity() && slot.lead == lead && slot.mandatory
            })
        })
    }

    pub(super) fn take_follower(
        &self,
        lead: OrderedJournalName,
    ) -> Result<Option<(Arc<dyn OrderedJournalFollower>, bool)>, OrderedJournalFollowerRefusal>
    {
        FOLLOWER_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let mut matching = scopes
                .iter()
                .rev()
                .filter(|slot| slot.runtime == self.runtime_identity() && slot.lead == lead);
            let Some(slot) = matching.next() else {
                return Ok(None);
            };
            if matching.any(|outer| outer.mandatory) {
                return Err(OrderedJournalFollowerRefusal {
                    detail: "A nested offer shadows a mandatory ordered journal follower"
                        .to_owned(),
                });
            }
            let follower = slot.follower.borrow_mut().take();
            match follower {
                Some(follower) => Ok(Some((follower, slot.mandatory))),
                None if slot.mandatory => Err(OrderedJournalFollowerRefusal {
                    detail: "The mandatory follower offer has already been used".to_owned(),
                }),
                None => Ok(None),
            }
        })
    }

    /// Positions follower payloads after every staged entry and the lead,
    /// which may share a journal with them.
    pub(super) fn position_followers(
        &self,
        staged: &[StagedJournalEntry],
        (lead_journal, lead): (OrderedJournalName, &OrderedJournalPublication),
        entries: Vec<(OrderedJournalName, Vec<u8>)>,
    ) -> Result<Vec<(OrderedJournalName, OrderedJournalPublication)>, OrderedJournalReadFailure>
    {
        let mut placed: Vec<(OrderedJournalName, OrderedJournalPublication)> = Vec::new();
        for (name, payload) in entries {
            let last = placed
                .iter()
                .rev()
                .find(|(journal, _)| *journal == name)
                .map(|(_, publication)| publication.position)
                .or_else(|| (name == lead_journal).then_some(lead.position))
                .or_else(|| {
                    staged
                        .iter()
                        .rev()
                        .find(|entry| entry.journal == name)
                        .map(|entry| entry.publication.position)
                });
            let base = match last {
                Some(position) => position,
                None => OrderedJournal::new(self, name).head_position()?,
            };
            let position = base
                .checked_add(1)
                .ok_or(OrderedJournalReadFailure::Damaged)?;
            placed.push((
                name,
                OrderedJournalPublication::new(position, payload, lead.placement, lead.deadline),
            ));
        }
        Ok(placed)
    }

    /// Puts entries taken for a refused lead back at the front of the stage.
    pub(super) fn restore_staged(&self, mut staged: Vec<StagedJournalEntry>) {
        let mut state = self.ordered_journal_state();
        staged.append(&mut state.staged);
        state.staged = staged;
    }
}
