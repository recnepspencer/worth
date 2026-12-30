//! A gesture is squashed on adoption. Its commits never enter the parent's
//! history. Pair slot names while the recipe is available and validate the
//! persisted observations against the actual landing before copying a row.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{
    dependencies, stored, Core, Error, MemoBinding, MemoDisclosure, Pinned, ProducerDecl, Reading,
    Save, Saves, Slot,
};
use crate::home::{DisclosureFingerprint, Fenced};
use crate::memo::stored::{GestureOffer, GestureSlots};
use worth_id::{BranchId, CommitId};
use worth_relational::{Reader, ReadsToCompare};

#[derive(Clone)]
pub(super) struct Destination {
    posture: DisclosureFingerprint,
    binding: MemoBinding,
}

impl Slot {
    pub(in crate::read::memo) fn prepare_adoption(
        &mut self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) {
        let parent = pinned.core.memo.lock().ok().and_then(|memo| {
            memo.gestures
                .get(&pinned.branch())
                .map(|slots| slots.parent)
        });
        let Some(parent) = parent else { return };
        let Ok(posture) = pinned.core.posture(pinned.reader, parent) else {
            return;
        };
        let epoch = self.disclosure.view.relation_epoch();
        if let Ok(key) = super::super::keys::durable(pinned, decl, reading, posture, epoch) {
            self.adoption = Some(Destination {
                posture,
                binding: MemoBinding::new(key),
            });
        }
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
                children: save.cached.demands.clone(),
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
        let mut candidates = Vec::new();
        for offer in self.offers {
            if offer.source != self.source.posture.bytes()
                || offer.parent != disclosure.posture.bytes()
                || offer.epoch != target.relation_epoch()
            {
                continue;
            }
            if let Ok(Some(save)) = offer.validate(&pinned, &disclosure, source) {
                candidates.push((offer, save));
            }
        }

        // A persisted parent must bring its entire demand tree. Only a
        // child already staged under its own parent-branch key counts.
        let mut staged = BTreeSet::new();
        let mut saves = Saves::default();
        while !candidates.is_empty() {
            let before = staged.len();
            let mut waiting = Vec::new();
            for (offer, save) in candidates {
                let Some(children) = offer.children.named() else {
                    continue;
                };
                if children.iter().all(|child| staged.contains(&child.binding)) {
                    staged.insert(offer.demand.binding);
                    saves.stage(save.slot, save.decl, &disclosure, save.cached);
                } else {
                    waiting.push((offer, save));
                }
            }
            if staged.len() == before {
                break;
            }
            candidates = waiting;
        }
        Slot::save(&pinned, saves)
    }
}

impl GestureOffer {
    fn validate(
        &self,
        pinned: &Pinned,
        disclosure: &MemoDisclosure,
        source: &worth_relational::ReadView,
    ) -> Result<Option<Save>, Error> {
        let Some(decl) = stored::producer(&pinned.core.program, self.demand.producer) else {
            return Ok(None);
        };
        let slot = Slot::of(self.demand, disclosure.clone());
        let Some(mut cached) = slot.row(pinned, decl)? else {
            return Ok(None);
        };
        // The last frame can differ from the frame that saved this slot.
        let old = source.settled_over(cached.from)?;
        if cached.demands.any() != self.children.any()
            || !cached.reads.can_compare(&old, &disclosure.view)
            || !dependencies::compare(
                pinned,
                disclosure,
                &cached.reads,
                &old,
                &ReadsToCompare::All,
            )?
            || disclosure.relying(pinned, &cached)?.is_none()
        {
            return Ok(None);
        }
        cached.demand.binding = self.target;
        cached.from = disclosure.commit();
        let slot = Slot::of(cached.demand, disclosure.clone());
        Ok(Some(Save {
            slot,
            decl,
            cached: Arc::new(cached),
        }))
    }
}
