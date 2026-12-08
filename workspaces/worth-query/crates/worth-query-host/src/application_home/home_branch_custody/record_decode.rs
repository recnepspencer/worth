//! Reading one custody frame back, refusing every other Home's and every
//! frame the encoder could not have written.
use super::import_vocabulary::{
    HomeReviewImport, MAXIMUM_IMPORTED_COMMITS, MAXIMUM_IMPORTED_RESOLUTIONS,
};
use super::record::{kind_tag, CustodyRecord, CHECKSUM_BYTES, MAGIC, VERSION};
use super::undo_history::{HomeRedoTip, HomeUndoStep, HomeUndoStepLabel};
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCommitProvenanceKind, HomeCustodyPrincipal,
    HomePromotionIntent, HomeReviewId, HomeReviewOpening,
};
use super::wire::Input;
use super::HomeBranchCustodyDenial as Denial;
use sha2::{Digest, Sha256};
use worth_foundational::facade::HomeIdentity;
use worth_runtime_world::facade::PinId;

pub(super) fn decode(
    home: HomeIdentity,
    position: u64,
    frame: &[u8],
) -> Result<(u64, CustodyRecord), Denial> {
    let body = frame
        .len()
        .checked_sub(CHECKSUM_BYTES)
        .ok_or(Denial::Malformed)?;
    let (body, checksum) = frame.split_at(body);
    if Sha256::digest(body).as_slice() != checksum {
        return Err(Denial::Malformed);
    }
    let mut input = Input(body);
    if input.take(MAGIC.len())? != MAGIC
        || input.array::<2>()? != VERSION.to_le_bytes()
        || input.array::<16>()? != home.bytes()
        || input.u64()? != position
    {
        return Err(Denial::Malformed);
    }
    let audit_count = input.u64()?;
    let record = decode_record(&mut input)?;
    if audit_count > position || (audit_count == 0 && record.audit().is_some()) {
        return Err(Denial::Malformed);
    }
    match input.0.is_empty() {
        true => Ok((audit_count, record)),
        false => Err(Denial::Malformed),
    }
}

fn decode_record(input: &mut Input<'_>) -> Result<CustodyRecord, Denial> {
    let tag = input.byte()?;
    Ok(match tag {
        0 => CustodyRecord::ReviewOpened {
            frontier_pin: PinId::from_retention_owner(input.u64()?),
            opening: decode_opening(input)?,
        },
        17 => CustodyRecord::ReviewImported {
            frontier_pin: PinId::from_retention_owner(input.u64()?),
            opening: decode_opening(input)?,
            import: decode_import(input)?,
            audit: decode_audit(input)?,
        },
        1..=5 | 7 | 16 | 22 => decode_review(tag, input)?,
        8 => CustodyRecord::PromotionAllocated(decode_intent(input)?),
        9 => CustodyRecord::PromotionBegun {
            promotion: input.u64()?,
            promoter: input.principal()?,
        },
        10 => CustodyRecord::PromotionLanded {
            promotion: input.u64()?,
            revision: input.u64()?,
            commit: input.u64()?,
        },
        11 => CustodyRecord::PromotionVoided {
            promotion: input.u64()?,
        },
        12 => {
            let [branch, revision, commit, origin] =
                [input.u64()?, input.u64()?, input.u64()?, input.u64()?];
            CustodyRecord::Provenance(HomeCommitProvenance {
                branch,
                revision,
                commit,
                origin,
                kind: kind_of(input.byte()?)?,
            })
        }
        13 => CustodyRecord::Audit(decode_audit(input)?),
        14 => CustodyRecord::PromotionReleased {
            promotion: input.u64()?,
        },
        15 => CustodyRecord::ProvenanceReconciled {
            branch: input.u64()?,
            revision: input.u64()?,
        },
        18 => {
            let [branch, commit, base] = [input.u64()?, input.u64()?, input.u64()?];
            let label = match (input.byte()?, input.text()?) {
                (0, text) if text.is_empty() => None,
                (1, text) => Some(HomeUndoStepLabel::new(text).map_err(|_| Denial::Malformed)?),
                _ => return Err(Denial::Malformed),
            };
            CustodyRecord::UndoStepRecorded(HomeUndoStep {
                branch,
                commit,
                base,
                label,
            })
        }
        19 => CustodyRecord::RedoTipPinned {
            branch: input.u64()?,
            tip: HomeRedoTip {
                tip_commit: input.u64()?,
                frontier_pin: PinId::from_retention_owner(input.u64()?),
            },
        },
        20 => CustodyRecord::RedoTipReleased {
            branch: input.u64()?,
        },
        21 => CustodyRecord::NavigationAudit {
            incarnation: input.u64()?,
            revision: input.u64()?,
            audit: decode_audit(input)?,
        },
        _ => return Err(Denial::Malformed),
    })
}

fn decode_review(tag: u8, input: &mut Input<'_>) -> Result<CustodyRecord, Denial> {
    let review = HomeReviewId(input.u64()?);
    let revision = input.u64()?;
    Ok(match tag {
        1 => CustodyRecord::ReviewResolved {
            review,
            revision,
            conflict: u32::from_le_bytes(input.array()?),
            choice: input.choice()?,
            author: input.principal()?,
        },
        2 => CustodyRecord::ReviewSealed {
            review,
            revision,
            digest: input.array()?,
            author: input.principal()?,
        },
        3 => CustodyRecord::ReviewSubmitted {
            review,
            revision,
            author: input.principal()?,
        },
        4 => CustodyRecord::ReviewCancelled { review, revision },
        22 => CustodyRecord::ReviewMaterialized {
            review,
            revision,
            candidate: super::HomeReviewCandidate::decode(input)?,
            digest: input.array()?,
        },
        5 => CustodyRecord::SettlementBegun {
            review,
            revision,
            key: input.array()?,
            expected_revision: input.u64()?,
            approver: input.principal()?,
        },
        16 => CustodyRecord::SettlementLanded {
            review,
            revision,
            commit: input.u64()?,
            audit: decode_audit(input)?,
        },
        _ if revision == 0 => CustodyRecord::SettlementVoided { review },
        _ => return Err(Denial::Malformed),
    })
}

pub(super) fn decode_import(input: &mut Input<'_>) -> Result<HomeReviewImport, Denial> {
    let (archive, root) = (input.array()?, input.array()?);
    let count = u32::from_le_bytes(input.array()?) as usize;
    if count > MAXIMUM_IMPORTED_COMMITS {
        return Err(Denial::Malformed);
    }
    let commits = (0..count).map(|_| input.u64()).collect::<Result<_, _>>()?;
    let digest = input.array()?;
    let count = u32::from_le_bytes(input.array()?) as usize;
    if count > MAXIMUM_IMPORTED_RESOLUTIONS {
        return Err(Denial::Malformed);
    }
    let resolutions = (0..count)
        .map(|_| Ok((u32::from_le_bytes(input.array()?), input.choice()?)))
        .collect::<Result<_, Denial>>()?;
    Ok(HomeReviewImport {
        archive,
        root,
        commits,
        digest,
        resolutions,
    })
}

pub(super) fn decode_opening(input: &mut Input<'_>) -> Result<HomeReviewOpening, Denial> {
    let [target_branch, target_revision, target_commit, source_branch, source_revision, source_commit] = [
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
    ];
    let conflicts = u32::from_le_bytes(input.array()?);
    let proposer = input.principal()?;
    let request_key = input.array()?;
    let sealed = match (input.byte()?, input.array::<32>()?) {
        (0, digest) if digest == [0; 32] => None,
        (1, digest) => Some(digest),
        _ => return Err(Denial::Malformed),
    };
    Ok(HomeReviewOpening {
        target_branch,
        target_revision,
        target_commit,
        source_branch,
        source_revision,
        source_commit,
        conflicts,
        proposer,
        request_key,
        sealed,
    })
}

pub(super) fn decode_intent(input: &mut Input<'_>) -> Result<HomePromotionIntent, Denial> {
    let [fork, fork_branch, fork_revision, fork_commit, target_branch, expected_revision] = [
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
        input.u64()?,
    ];
    Ok(HomePromotionIntent {
        fork,
        fork_branch,
        fork_revision,
        fork_commit,
        target_branch,
        expected_revision,
        options: input.array()?,
        principal: input.principal()?,
    })
}

pub(super) fn decode_audit(input: &mut Input<'_>) -> Result<HomeBranchAudit, Denial> {
    let principal = input.principal()?;
    let operation = input.text()?;
    let branch = input.text()?;
    let revision = input.optional()?;
    let refused = input.byte()?;
    let refusal = input.text()?;
    let refusal = match refused {
        0 if refusal.is_empty() => None,
        1 => Some(refusal),
        _ => return Err(Denial::Malformed),
    };
    Ok(HomeBranchAudit {
        principal,
        operation,
        branch,
        revision,
        refusal,
    })
}

pub(super) fn kind_of(tag: u8) -> Result<HomeCommitProvenanceKind, Denial> {
    use HomeCommitProvenanceKind as Kind;
    [
        Kind::Merge,
        Kind::CherryPick,
        Kind::Revert,
        Kind::Promote,
        Kind::Reapply,
    ]
    .into_iter()
    .find(|kind| kind_tag(*kind) == tag)
    .ok_or(Denial::Malformed)
}
