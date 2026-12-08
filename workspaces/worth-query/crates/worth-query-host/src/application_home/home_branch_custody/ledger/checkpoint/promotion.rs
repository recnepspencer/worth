//! Checkpoint representation of promotion intent and its current fate.
use std::sync::Arc;

use worth_execution::ExecutionRequest;

use super::{CustodyLedger, Denial};
use crate::application_home::home_branch_custody::{
    record::encode_intent,
    record_decode::decode_intent,
    wire::{Frame, Input},
    HomePromotionEntry, HomePromotionFate as Fate, HomePromotionKey,
};

impl CustodyLedger {
    pub(super) fn emit_promotions(&self, out: &mut Frame<'_>) {
        out.u64(self.promotion_keys.len() as u64);
        for (ordinal, key) in &self.promotion_keys {
            let entry = &self.promotions[key];
            out.u64(*ordinal);
            out.bytes(&key.0);
            encode_intent(&entry.intent, out);
            match entry.fate {
                Fate::Allocated => out.tag(0),
                Fate::Settling => out.tag(1),
                Fate::Settled { revision, commit } => {
                    out.tag(2);
                    out.u64(revision);
                    out.u64(commit);
                }
                Fate::NotCommitted => out.tag(3),
            }
            out.tag(u8::from(entry.promoter.is_some()));
            if let Some(promoter) = &entry.promoter {
                out.principal(promoter);
            }
        }
    }

    pub(super) fn restore_promotions(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(42)? {
            request.consult().map_err(Denial::Execution)?;
            let ordinal = input.u64()?;
            let key = HomePromotionKey(input.array()?);
            if ordinal == 0
                || ordinal > self.position
                || self
                    .promotion_keys
                    .last_key_value()
                    .is_some_and(|(prior, _)| *prior >= ordinal)
                || self.promotions.contains_key(&key)
            {
                return Err(Denial::Malformed);
            }
            let intent = Arc::new(decode_intent(input)?);
            let fate = match input.byte()? {
                0 => Fate::Allocated,
                1 => Fate::Settling,
                2 => Fate::Settled {
                    revision: input.u64()?,
                    commit: input.u64()?,
                },
                3 => Fate::NotCommitted,
                _ => return Err(Denial::Malformed),
            };
            let promoter = match input.byte()? {
                0 => None,
                1 => Some(input.principal()?),
                _ => return Err(Denial::Malformed),
            };
            if matches!(fate, Fate::Settling | Fate::Settled { .. }) && promoter.is_none() {
                return Err(Denial::Malformed);
            }
            self.promotion_keys.insert(ordinal, key);
            self.promotions.insert(
                key,
                HomePromotionEntry {
                    ordinal,
                    key,
                    intent,
                    fate,
                    promoter,
                },
            );
        }
        Ok(())
    }
}
