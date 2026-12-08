//! Checkpoint representation of one review at its recorded revision.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{PinId, PreparedWorldCheckpoint};

use super::{CustodyLedger, Denial, HomeReviewId};
use crate::application_home::home_branch_custody::{
    record::encode_opening,
    record_decode::decode_opening,
    wire::{Frame, Input},
    HomeReviewCandidate, HomeReviewEntry, HomeReviewPhase as Phase, HomeReviewSettlement,
};

impl CustodyLedger {
    pub(super) fn emit_reviews(&self, world: &PreparedWorldCheckpoint, out: &mut Frame<'_>) {
        let reviews = || {
            self.reviews.values().filter(|entry| {
                let retired = world.is_branch_retired(entry.opening.source_branch)
                    || world.is_branch_retired(entry.opening.target_branch);
                let imported = self
                    .imports
                    .binary_search_by_key(&entry.id, |import| import.review)
                    .is_ok();
                retain_review(entry.phase, imported, retired)
            })
        };
        out.u64(reviews().count() as u64);
        for entry in reviews() {
            out.u64(entry.id.0);
            out.u64(entry.frontier_pin.ordinal());
            out.u64(entry.revision);
            out.tag(match entry.phase {
                Phase::Open => 0,
                Phase::Sealed => 1,
                Phase::Proposed => 2,
                Phase::Settling => 3,
                Phase::Settled => 4,
                Phase::Cancelled => 5,
            });
            encode_opening(&entry.opening, out);
            out.optional_digest(entry.digest);
            out.tag(u8::from(entry.candidate.is_some()));
            if let Some(candidate) = entry.candidate {
                candidate.emit(out);
            }
            out.u64(entry.resolutions.len() as u64);
            for (&conflict, choice) in &entry.resolutions {
                out.bytes(&conflict.to_le_bytes());
                out.choice(choice);
            }
            out.u64(entry.authors.len() as u64);
            for author in &entry.authors {
                out.principal(author);
            }
            out.tag(u8::from(entry.settlement.is_some()));
            if let Some(settlement) = &entry.settlement {
                out.bytes(&settlement.key);
                out.principal(&settlement.approver);
                out.u64(settlement.expected_revision);
                out.tag(u8::from(settlement.landed.is_some()));
                if let Some((revision, commit)) = settlement.landed {
                    out.u64(revision);
                    out.u64(commit);
                }
                out.optional_digest(settlement.audit_digest);
            }
        }
    }

    pub(super) fn restore_reviews(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(25)? {
            request.consult().map_err(Denial::Execution)?;
            let entry = read_review(input)?;
            if entry.id.0 == 0
                || entry.id.0 > self.position
                || self
                    .reviews
                    .last_key_value()
                    .is_some_and(|(id, _)| *id >= entry.id)
                || self
                    .requests
                    .insert(entry.opening.request_key, entry.id)
                    .is_some()
            {
                return Err(Denial::Malformed);
            }
            if !matches!(entry.phase, Phase::Settled | Phase::Cancelled) {
                if !self.review_pins.insert(entry.frontier_pin)
                    || entry
                        .candidate
                        .is_some_and(|candidate| !self.review_pins.insert(candidate.frontier_pin))
                {
                    return Err(Denial::Malformed);
                }
            }
            self.reviews.insert(entry.id, entry);
        }
        Ok(())
    }
}

/// A cancelled review no longer pins history. Its request remains resumable
/// while both branches exist. Archive imports also keep their origin receipt
/// so a surviving descendant cannot re-export imported events.
fn retain_review(phase: Phase, imported: bool, retired: bool) -> bool {
    !matches!(phase, Phase::Cancelled) || imported || !retired
}

fn read_review(input: &mut Input<'_>) -> Result<HomeReviewEntry, Denial> {
    let id = HomeReviewId(input.u64()?);
    let frontier_pin = PinId::from_retention_owner(input.u64()?);
    let revision = input.u64()?;
    let phase = match input.byte()? {
        0 => Phase::Open,
        1 => Phase::Sealed,
        2 => Phase::Proposed,
        3 => Phase::Settling,
        4 => Phase::Settled,
        5 => Phase::Cancelled,
        _ => return Err(Denial::Malformed),
    };
    let opening = decode_opening(input)?;
    let digest = input.optional_digest()?;
    let candidate = match input.byte()? {
        0 => None,
        1 => Some(HomeReviewCandidate::decode(input)?),
        _ => return Err(Denial::Malformed),
    };
    let mut resolutions = BTreeMap::new();
    for _ in 0..input.rows(7)? {
        let conflict = u32::from_le_bytes(input.array()?);
        let choice = input.choice()?;
        if conflict >= opening.conflicts
            || resolutions
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= conflict)
        {
            return Err(Denial::Malformed);
        }
        resolutions.insert(conflict, choice);
    }
    let mut authors = BTreeSet::new();
    for _ in 0..input.rows(8)? {
        let author = input.principal()?;
        if authors.last().is_some_and(|prior| prior >= &author) {
            return Err(Denial::Malformed);
        }
        authors.insert(author);
    }
    let settlement = match input.byte()? {
        0 => None,
        1 => Some(read_settlement(input)?),
        _ => return Err(Denial::Malformed),
    };
    let settled = settlement.as_ref().and_then(|settlement| settlement.landed);
    if !authors.contains(&opening.proposer)
        || settlement.is_some() != matches!(phase, Phase::Settling | Phase::Settled)
        || settled.is_some() != (phase == Phase::Settled)
        || candidate.is_some_and(|candidate| {
            digest.is_none()
                || matches!(phase, Phase::Open | Phase::Sealed)
                || !candidate.fits(&opening)
                || settled.is_some_and(|(_, commit)| commit != candidate.review_branch_head)
        })
    {
        return Err(Denial::Malformed);
    }
    Ok(HomeReviewEntry {
        id,
        opening: Arc::new(opening),
        frontier_pin,
        phase,
        revision,
        resolutions,
        digest,
        candidate,
        authors,
        settlement,
    })
}

fn read_settlement(input: &mut Input<'_>) -> Result<HomeReviewSettlement, Denial> {
    let key = input.array()?;
    let approver = input.principal()?;
    let expected_revision = input.u64()?;
    let landed = match input.byte()? {
        0 => None,
        1 => Some((input.u64()?, input.u64()?)),
        _ => return Err(Denial::Malformed),
    };
    let audit_digest = input.optional_digest()?;
    if landed.is_some() != audit_digest.is_some() {
        return Err(Denial::Malformed);
    }
    Ok(HomeReviewSettlement {
        key,
        approver,
        expected_revision,
        landed,
        audit_digest,
    })
}
