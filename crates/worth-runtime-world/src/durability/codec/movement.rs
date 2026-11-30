//! The recorded merge parent and authenticated decision of a movement.
use super::fields::{head, number, Emit, Read};
use crate::branch::{BranchProtection, BranchProtectionState, FrontierTag, HomeFrontierId};
use crate::durability::artifact::{
    WorldMergeSource, WorldReferencePolicyChange, WorldReferencePolicyRecord,
};
use crate::durability::{WorldDurableFrameDenial as Frame, WorldOpenAttemptRecord};
use crate::retention::frontier_pin::PinId;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableWorldOwnerIdentity, HomeIncarnation,
};
use worth_proof::{
    ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};

pub(super) fn write_open(out: &mut Emit<'_>, open: &WorldOpenAttemptRecord) -> Result<(), Frame> {
    open.validate_description()?;
    number(out, open.commit_generation)?;
    match &open.merge {
        None => out(&[0])?,
        Some(source) => {
            out(&[1])?;
            number(out, source.commit.ordinal())?;
            number(out, source.commit_generation)?;
        }
    }
    write_decision(out, open.movement.as_ref())
}

type OpenMovement = (u64, Option<WorldMergeSource>, Option<ReferenceMoveDecision>);

pub(super) fn read_open(
    input: &mut Read<'_>,
    owner: DurableWorldOwnerIdentity,
) -> Result<OpenMovement, Frame> {
    let commit_generation = input.number()?;
    let merge = match input.fixed::<1>()? {
        [0] => None,
        [1] => Some(WorldMergeSource {
            commit: DurableCompositeCommitIdentity::from_recorded(owner, input.number()?),
            commit_generation: input.number()?,
        }),
        _ => return Err(Frame::Malformed),
    };
    Ok((commit_generation, merge, read_decision(input)?))
}

const KINDS: [ReferenceMoveKind; 5] = [
    ReferenceMoveKind::Write,
    ReferenceMoveKind::Merge,
    ReferenceMoveKind::FastForward,
    ReferenceMoveKind::Retire,
    ReferenceMoveKind::Administer,
];

pub(super) fn write_decision(
    out: &mut Emit<'_>,
    decision: Option<&ReferenceMoveDecision>,
) -> Result<(), Frame> {
    let Some(decision) = decision else {
        return out(&[0]);
    };
    let scope = &decision.scope;
    out(&[1])?;
    for value in [
        scope.home_incarnation,
        scope.ref_incarnation,
        scope.expected_revision,
        scope.authority_ref,
        scope.auth_epoch,
        scope.protection_epoch,
    ] {
        number(out, value)?;
    }
    let kind = KINDS
        .iter()
        .position(|kind| *kind == scope.move_kind)
        .expect("every kind has a tag");
    let abilities = decision.abilities;
    out(&[
        kind as u8,
        u8::from(abilities.merge)
            | u8::from(abilities.bound_review) << 1
            | u8::from(abilities.administer) << 2,
    ])?;
    out(&decision.draft_digest)?;
    out(&decision.principal)
}

pub(super) fn read_decision(input: &mut Read<'_>) -> Result<Option<ReferenceMoveDecision>, Frame> {
    match input.fixed::<1>()? {
        [0] => return Ok(None),
        [1] => {}
        _ => return Err(Frame::Malformed),
    }
    let home_incarnation = input.number()?;
    let ref_incarnation = input.number()?;
    let expected_revision = input.number()?;
    let authority_ref = input.number()?;
    let auth_epoch = input.number()?;
    let protection_epoch = input.number()?;
    let [kind, abilities] = input.fixed::<2>()?;
    if abilities > 0b111 {
        return Err(Frame::Malformed);
    }
    Ok(Some(ReferenceMoveDecision {
        scope: ReferenceMoveScope {
            home_incarnation,
            ref_incarnation,
            expected_revision,
            move_kind: *KINDS.get(usize::from(kind)).ok_or(Frame::Malformed)?,
            authority_ref,
            auth_epoch,
            protection_epoch,
        },
        draft_digest: input.fixed()?,
        principal: input.fixed()?,
        abilities: ReferenceMoveAbilities {
            merge: abilities & 1 != 0,
            bound_review: abilities & 2 != 0,
            administer: abilities & 4 != 0,
        },
    }))
}

pub(super) fn write_policy(
    out: &mut Emit<'_>,
    policy: &WorldReferencePolicyRecord,
) -> Result<(), Frame> {
    policy.validate_description()?;
    head(out, &policy.head)?;
    number(out, policy.publishing_incarnation.get())?;
    match &policy.change {
        WorldReferencePolicyChange::Protection { state, decision } => {
            out(&[0, state.rules.bits()])?;
            number(out, state.epoch)?;
            write_decision(out, Some(decision))
        }
        WorldReferencePolicyChange::Tag(tag) => {
            out(&[1])?;
            let frontier = tag.frontier();
            for value in [
                frontier.home_incarnation(),
                frontier.sequence(),
                tag.pin().ordinal(),
                tag.tagged_ref(),
                tag.product_revision(),
            ] {
                number(out, value)?;
            }
            out(frontier.manifest_digest())
        }
    }
}

pub(super) fn read_policy(input: &mut Read<'_>) -> Result<WorldReferencePolicyRecord, Frame> {
    let head = input.head()?;
    let publishing_incarnation =
        HomeIncarnation::from_recorded(input.number()?).ok_or(Frame::Malformed)?;
    let change = match input.fixed::<1>()? {
        [0] => {
            let [bits] = input.fixed::<1>()?;
            WorldReferencePolicyChange::Protection {
                state: BranchProtectionState {
                    rules: BranchProtection::from_bits(bits).ok_or(Frame::Malformed)?,
                    epoch: input.number()?,
                },
                decision: read_decision(input)?.ok_or(Frame::Malformed)?,
            }
        }
        [1] => {
            let home_incarnation = input.number()?;
            let sequence = input.number()?;
            let pin = PinId::from_retention_owner(input.number()?);
            let tagged_ref = input.number()?;
            let product_revision = input.number()?;
            WorldReferencePolicyChange::Tag(FrontierTag::new(
                HomeFrontierId::from_recorded(home_incarnation, sequence, input.fixed()?),
                pin,
                tagged_ref,
                product_revision,
            ))
        }
        _ => return Err(Frame::Malformed),
    };
    let policy = WorldReferencePolicyRecord {
        head,
        change,
        publishing_incarnation,
    };
    policy.validate_description()?;
    Ok(policy)
}
