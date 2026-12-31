//! A gesture is squashed on adoption. Its commits never enter the parent's
//! history. Pair slot names while the recipe is available and validate the
//! persisted observations against the actual landing before copying a row.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{
    binding, dependencies, stored, Compared, Core, Error, MemoBinding, MemoDisclosure, Pinned,
    Save, Saves, Slot,
};
use crate::home::{DisclosureFingerprint, Fenced};
use crate::memo::stored::{GestureOffer, GestureSlots};
use worth_id::{BranchId, CommitId};
use worth_relational::{Reader, ReadsToCompare, RecordedRead, RecordedReads};

/// The answers a reading was given: whose, and which.
fn given(reads: &RecordedReads) -> impl Iterator<Item = ([u8; 32], [u8; 32])> + '_ {
    reads.reads().iter().filter_map(|read| {
        if let RecordedRead::Asked {
            recipe,
            question,
            answer_digest,
        } = read
        {
            return Some((recipe.question_key(question), *answer_digest));
        }
        None
    })
}

#[derive(Clone)]
pub(super) struct Destination {
    posture: DisclosureFingerprint,
    binding: MemoBinding,
}

impl Slot {
    pub(in crate::read::answers) fn prepare_adoption(&mut self, pinned: &Pinned) {
        let parent = pinned.core.memo.lock().ok().and_then(|memo| {
            memo.gestures
                .get(&pinned.branch())
                .map(|slots| slots.parent)
        });
        let Some(parent) = parent else { return };
        let Ok(posture) = pinned.core.posture(pinned.reader, parent) else {
            return;
        };
        self.adoption = Some(Destination {
            posture,
            binding: binding(&pinned.core.program, &self.demand.identity, posture),
        });
    }
}

impl GestureSlots {
    pub(super) fn record(&mut self, pinned: &Pinned, save: &Save) {
        let slot = &save.slot;
        // A nested save can replace the row without reopening its recipe.
        // Its predecessor's demand tree no longer describes this binding.
        let Some(destination) = &slot.adoption else {
            self.offers.remove(&slot.demand.binding);
            return;
        };
        self.offers.insert(
            slot.demand.binding,
            GestureOffer {
                reader: pinned.reader,
                source: slot.disclosure.posture.bytes(),
                parent: destination.posture.bytes(),
                epoch: slot.disclosure.view.relation_epoch(),
                demand: slot.demand,
                target: destination.binding,
                digest: save.cached.digest(),
                children: given(&save.cached.reads)
                    .map(|(identity, digest)| {
                        let posture = slot.disclosure.posture;
                        (binding(&pinned.core.program, &identity, posture), digest)
                    })
                    .collect(),
                at: pinned.commit(),
                units: save.cached.units(),
                bytes: save.cached.answer_bytes(),
            },
        );
        if self.offers.len() > pinned.core.config.engine.memo_policy().max_entries().get() {
            self.offers.pop_first();
        }
    }

    pub(crate) fn capture(core: &Core, gesture: BranchId) -> Vec<Adoption> {
        let Some(slots) = core
            .memo
            .lock()
            .ok()
            .and_then(|mut memo| memo.gestures.remove(&gesture))
        else {
            return Vec::new();
        };
        let mut readers = BTreeMap::new();
        for offer in slots.offers.into_values() {
            readers
                .entry(offer.reader)
                .or_insert_with(Vec::new)
                .push(offer);
        }
        readers
            .into_iter()
            .filter_map(|(reader, offers)| {
                let source = core.open_view(gesture, reader, None).ok()?;
                Some(Adoption {
                    reader,
                    source,
                    offers,
                })
            })
            .collect()
    }
}

pub(crate) struct Adoption {
    reader: Reader,
    source: Fenced,
    offers: Vec<GestureOffer>,
}

impl Adoption {
    pub(crate) fn promote(
        self,
        core: &Arc<Core>,
        parent: BranchId,
        commit: CommitId,
    ) -> Result<(), Error> {
        let pinned = Pinned::new(
            core.clone(),
            core.open_view(parent, self.reader, Some(commit))?,
            self.reader,
        );
        let disclosure = MemoDisclosure::capture(&pinned)?;
        let source = &self.source.view;
        let target = &disclosure.view;
        if !target.shares_gesture_authority(source)? {
            return Ok(());
        }
        // Order by child bindings alone. Every completed batch leaves only
        // metadata behind, so independent trees never compete for staging.
        let limit = core.config.engine.memo_policy().max_resident_bytes();
        let mut promoted = BTreeMap::new();
        let mut pending = self.offers;
        while !pending.is_empty() {
            let before = promoted.len();
            let mut waiting = Vec::new();
            for offer in pending {
                if offer.source != self.source.posture.bytes()
                    || offer.parent != disclosure.posture.bytes()
                    || offer.epoch != target.relation_epoch()
                {
                    continue;
                }
                // A child saved again since would settle to another answer.
                let landed = |(child, given): (&MemoBinding, &[u8; 32])| {
                    (promoted.get(child)).is_some_and(|saved: &GestureOffer| saved.digest == *given)
                };
                if !offer.children.iter().all(landed) {
                    waiting.push(offer);
                } else if offer.fits(&promoted, limit)
                    && offer.promote(&pinned, &disclosure, source).unwrap_or(false)
                {
                    promoted.insert(offer.demand.binding, offer);
                }
            }
            if promoted.len() == before {
                break;
            }
            pending = waiting;
        }
        Ok(())
    }
}

impl GestureOffer {
    /// Count each distinct descendant once even when several paths share it.
    fn fits(&self, promoted: &BTreeMap<MemoBinding, Self>, mut remaining: usize) -> bool {
        let mut seen = BTreeSet::from([self.demand.binding]);
        let mut stack = vec![self];
        while let Some(offer) = stack.pop() {
            let Some(left) = remaining.checked_sub(offer.bytes) else {
                return false;
            };
            remaining = left;
            for child in offer.children.keys() {
                let Some(saved) = promoted.get(child) else {
                    return false;
                };
                if seen.insert(*child) {
                    stack.push(saved);
                }
            }
        }
        true
    }

    /// All children already have parent slots. Save this row as one batch,
    /// holding the reservation through validation and publication only.
    fn promote(
        &self,
        pinned: &Pinned,
        disclosure: &MemoDisclosure,
        source: &worth_relational::ReadView,
    ) -> Result<bool, Error> {
        let Some(decl) = stored::producer(&pinned.core.program, self.demand.producer) else {
            return Ok(false);
        };
        let mut memo = pinned.core.memo.lock()?;
        let charge = memo.reserve((self.units, self.bytes), true, &mut Default::default());
        let Some(_charge) = charge else {
            memo.not_admitted();
            return Ok(false);
        };
        drop(memo);
        let slot = Slot::of(self.demand, disclosure.clone());
        let Some(mut cached) = slot.row(pinned, decl, Some(self))? else {
            return Ok(false);
        };
        // The last frame can differ from the frame that saved this slot.
        let old = source.settled_over(cached.from)?;
        // Its children were promoted before it, each with the answer it gave.
        if given(&cached.reads).count() != 0 && self.children.is_empty()
            || !cached.reads.can_compare(&old, &disclosure.view)
            || dependencies::compare(
                pinned,
                disclosure,
                &cached.reads,
                &old,
                &ReadsToCompare::All,
            )? == Compared::Moved
            || disclosure.relying(pinned, &cached)?.is_none()
        {
            return Ok(false);
        }
        cached.demand.binding = self.target;
        cached.from = disclosure.commit();
        let slot = Slot::of(cached.demand, disclosure.clone());
        let mut saves = Saves::default();
        saves.stage(slot, decl, disclosure, Arc::new(cached));
        Slot::save(pinned, saves, &pinned.core.admission_work())?;
        disclosure.current(pinned)
    }
}
