//! The recorded source and authenticated decision of a movement.
use super::fields::{head, number, Emit, Read};
use crate::branch::{BranchProtection, BranchProtectionState, FrontierTag, HomeFrontierId};
use crate::durability::artifact::{
    WorldMovementRole, WorldMovementSource, WorldReferencePolicyChange, WorldReferencePolicyRecord,
};
use crate::durability::{
    WorldDurableFrameDenial as Frame, WorldNavigationRecord, WorldOpenAttemptRecord,
};
use crate::history::PatchDirection;
use crate::retention::frontier_pin::PinId;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableWorldOwnerIdentity, HomeIncarnation,
};
use worth_proof::{
    ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};
use worth_runtime_world_history_dag::facade::CommitParentEdge;

pub(super) fn write_open(out: &mut Emit<'_>, open: &WorldOpenAttemptRecord) -> Result<(), Frame> {
    open.validate_description()?;
    number(out, open.commit_generation)?;
    write_source(out, open.source.as_ref())?;
    write_decision(out, open.movement.as_ref())
}

fn write_source(out: &mut Emit<'_>, source: Option<&WorldMovementSource>) -> Result<(), Frame> {
    let Some(source) = source else {
        return out(&[0]);
    };
    let role = match source.role {
        WorldMovementRole::Merged => 1,
        WorldMovementRole::Patched { .. } => 2,
    };
    out(&[role])?;
    number(out, source.commit.ordinal())?;
    number(out, source.commit_generation)?;
    match source.role {
        WorldMovementRole::Merged => Ok(()),
        WorldMovementRole::Patched {
            parent,
            edge,
            direction,
        } => {
            number(out, parent.ordinal())?;
            let direction = DIRECTIONS
                .iter()
                .position(|named| *named == direction)
                .expect("every direction has a tag");
            out(&[edge.index(), direction as u8])
        }
    }
}

fn read_source(
    input: &mut Read<'_>,
    owner: DurableWorldOwnerIdentity,
) -> Result<Option<WorldMovementSource>, Frame> {
    let role = match input.fixed::<1>()? {
        [0] => return Ok(None),
        [role @ (1 | 2)] => role,
        _ => return Err(Frame::Malformed),
    };
    let commit = DurableCompositeCommitIdentity::from_recorded(owner, input.number()?);
    let commit_generation = input.number()?;
    let role = if role == 1 {
        WorldMovementRole::Merged
    } else {
        let parent = DurableCompositeCommitIdentity::from_recorded(owner, input.number()?);
        let [edge, direction] = input.fixed::<2>()?;
        WorldMovementRole::Patched {
            parent,
            edge: CommitParentEdge::from_index(edge).ok_or(Frame::Malformed)?,
            direction: *DIRECTIONS
                .get(usize::from(direction))
                .ok_or(Frame::Malformed)?,
        }
    };
    Ok(Some(WorldMovementSource {
        commit,
        commit_generation,
        role,
    }))
}

const DIRECTIONS: [PatchDirection; 3] = [
    PatchDirection::Forward,
    PatchDirection::Compensate,
    PatchDirection::Reapply,
];

type OpenMovement = (
    u64,
    Option<WorldMovementSource>,
    Option<ReferenceMoveDecision>,
);

pub(super) fn read_open(
    input: &mut Read<'_>,
    owner: DurableWorldOwnerIdentity,
) -> Result<OpenMovement, Frame> {
    let commit_generation = input.number()?;
    let source = read_source(input, owner)?;
    Ok((commit_generation, source, read_decision(input)?))
}

const KINDS: [ReferenceMoveKind; 6] = [
    ReferenceMoveKind::Write,
    ReferenceMoveKind::Merge,
    ReferenceMoveKind::FastForward,
    ReferenceMoveKind::Retire,
    ReferenceMoveKind::Administer,
    ReferenceMoveKind::Navigate,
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
            | u8::from(abilities.administer) << 2
            | u8::from(abilities.distinct_approver) << 3,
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
    if abilities > 0b1111 {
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
            distinct_approver: abilities & 8 != 0,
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
            let bits = state.rules.bits();
            if bits <= LEGACY_PROTECTION_MASK {
                out(&[0, bits as u8])?;
            } else {
                out(&[2])?;
                out(&bits.to_le_bytes())?;
            }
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
        [tag @ (0 | 2)] => {
            let bits = match tag {
                0 => u16::from(input.fixed::<1>()?[0]),
                _ => u16::from_le_bytes(input.fixed::<2>()?),
            };
            if (tag == 0) != (bits <= LEGACY_PROTECTION_MASK) {
                return Err(Frame::Malformed);
            }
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

const LEGACY_PROTECTION_MASK: u16 = 0b11_1111;

/// Both heads, the publishing incarnation, the decision and workspace metadata.
pub(super) fn write_navigation(
    out: &mut Emit<'_>,
    navigation: &WorldNavigationRecord,
) -> Result<(), Frame> {
    navigation.validate_description()?;
    head(out, &navigation.expected)?;
    head(out, &navigation.selected)?;
    number(out, navigation.publishing_incarnation.get())?;
    write_decision(out, navigation.movement.as_ref())?;
    super::workspace_metadata::write_principal(out, navigation.principal.as_ref())?;
    super::workspace_metadata::write_group_label(out, navigation.group_label.as_deref())
}

pub(super) fn read_navigation(input: &mut Read<'_>) -> Result<WorldNavigationRecord, Frame> {
    let navigation = WorldNavigationRecord {
        expected: input.head()?,
        selected: input.head()?,
        publishing_incarnation: HomeIncarnation::from_recorded(input.number()?)
            .ok_or(Frame::Malformed)?,
        movement: read_decision(input)?,
        principal: super::workspace_metadata::read_principal(input)?,
        group_label: super::workspace_metadata::read_group_label(input)?,
    };
    navigation.validate_description()?;
    Ok(navigation)
}
