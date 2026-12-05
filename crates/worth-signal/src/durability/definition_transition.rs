//! Signal declarations and Bridge's opaque authored section move together.
use super::{
    frame, SignalAuthoredImage, SignalDurableFrameDenial as D, SignalRuntimeAuthoredImage,
};
use sha2::{Digest, Sha256};
use std::ops::Range;
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational::facade::{
    DurableSignalBranchIdentity, DurableSignalConditionalDefinitionOccurrence,
    SignalDefinitionTransitionIdentity, SignalDefinitionTransitionReference,
};

const MATERIALIZED_DEFINITION: u32 = 1;
const INHERITED_DEFINITION: u32 = 6;

/// The contents and version are defined and readmitted by Bridge, never Store.
/// This descriptive carrier grants no installed-definition authority.
#[derive(Clone, Debug)]
pub struct SignalBridgeAuthoredSection {
    bytes: ExecutionImmutableBytes,
    range: Range<usize>,
}
impl SignalBridgeAuthoredSection {
    pub fn from_bridge_bytes(bytes: ExecutionImmutableBytes) -> Result<Self, D> {
        if bytes.bytes().len() > 16 << 20 {
            return Err(D::SizeLimit);
        }
        let range = 0..bytes.bytes().len();
        Ok(Self { bytes, range })
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes.bytes()[self.range.clone()]
    }
}
#[derive(Clone, Debug)]
pub struct SignalDefinitionTransitionArtifact {
    bytes: ExecutionImmutableBytes,
    digest: [u8; 32],
    identity: SignalDefinitionTransitionIdentity,
    branch: DurableSignalBranchIdentity,
    predecessor: Option<SignalDefinitionTransitionReference>,
    topology: Option<ImageRanges>,
    conditional: Range<usize>,
    bridge: Range<usize>,
}
impl SignalDefinitionTransitionArtifact {
    pub fn capture(
        execution: &ExecutionRequest<'_, '_>,
        identity: SignalDefinitionTransitionIdentity,
        branch: DurableSignalBranchIdentity,
        predecessor: Option<SignalDefinitionTransitionReference>,
        image: &SignalAuthoredImage,
        runtime: &SignalRuntimeAuthoredImage,
        conditional: &[DurableSignalConditionalDefinitionOccurrence],
        bridge: &SignalBridgeAuthoredSection,
    ) -> Result<Self, D> {
        if image.branch().owner() != identity.owner()
            || runtime.branch().owner() != identity.owner()
        {
            return Err(D::ForeignOwner);
        }
        if image.branch() != branch || runtime.branch() != branch {
            return Err(D::ForeignBranch);
        }
        Self::capture_definition(
            execution,
            identity,
            branch,
            predecessor,
            Some((image, runtime)),
            conditional,
            bridge,
        )
    }

    pub(crate) fn capture_fork(
        execution: &ExecutionRequest<'_, '_>,
        identity: SignalDefinitionTransitionIdentity,
        branch: DurableSignalBranchIdentity,
        source: SignalDefinitionTransitionReference,
        conditional: &[DurableSignalConditionalDefinitionOccurrence],
        bridge: &SignalBridgeAuthoredSection,
    ) -> Result<Self, D> {
        Self::capture_definition(
            execution,
            identity,
            branch,
            Some(source),
            None,
            conditional,
            bridge,
        )
    }

    fn capture_definition(
        execution: &ExecutionRequest<'_, '_>,
        identity: SignalDefinitionTransitionIdentity,
        branch: DurableSignalBranchIdentity,
        predecessor: Option<SignalDefinitionTransitionReference>,
        images: Option<(&SignalAuthoredImage, &SignalRuntimeAuthoredImage)>,
        conditional: &[DurableSignalConditionalDefinitionOccurrence],
        bridge: &SignalBridgeAuthoredSection,
    ) -> Result<Self, D> {
        if identity.ordinal() == 0 {
            return Err(D::Malformed);
        }
        if identity.owner() != branch.owner()
            || predecessor.is_some_and(|p| p.identity().owner() != identity.owner())
        {
            return Err(D::ForeignOwner);
        }
        let mut previous = None;
        for row in conditional {
            if row.node().branch().owner() != identity.owner() {
                return Err(D::ForeignOwner);
            }
            if row.node().branch() != branch {
                return Err(D::ForeignBranch);
            }
            if row.occurrence().ordinal() == 0 || previous.is_some_and(|node| node >= row.node()) {
                return Err(D::Malformed);
            }
            previous = Some(row.node());
        }
        let kind = if images.is_some() {
            MATERIALIZED_DEFINITION
        } else {
            INHERITED_DEFINITION
        };
        let bytes = frame::encode(kind, execution, &mut |out| {
            out.owner(identity.owner())?;
            out.number(identity.ordinal())?;
            out.branch(branch)?;
            out.byte(u8::from(predecessor.is_some()))?;
            if let Some(previous) = predecessor {
                out.definition(previous)?;
            }
            if let Some((image, runtime)) = images {
                out.blob(image.as_bytes())?;
                out.blob(runtime.as_bytes())?;
            }
            out.number(conditional.len() as u64)?;
            for row in conditional {
                out.conditional_definition(*row)?;
            }
            out.blob(bridge.as_bytes())
        })?;
        frame::admit_work(execution, bytes.bytes().len().saturating_mul(2))?;
        Self::readmit_owned(bytes)
    }
    pub fn readmit_bytes(execution: &ExecutionRequest<'_, '_>, bytes: &[u8]) -> Result<Self, D> {
        frame::admit_work(execution, bytes.len().saturating_mul(3))?;
        let fields = Self::inspect(bytes)?;
        Ok(Self::from_fields(
            frame::copy_bytes(execution, bytes)?,
            fields,
        ))
    }
    pub(super) fn readmit_owned(bytes: ExecutionImmutableBytes) -> Result<Self, D> {
        let fields = Self::inspect(bytes.bytes())?;
        Ok(Self::from_fields(bytes, fields))
    }
    fn from_fields(bytes: ExecutionImmutableBytes, fields: DefinitionFields) -> Self {
        let DefinitionFields {
            identity,
            branch,
            predecessor,
            topology,
            conditional,
            bridge,
        } = fields;
        Self {
            digest: Sha256::digest(bytes.bytes()).into(),
            bytes,
            identity,
            branch,
            predecessor,
            topology,
            conditional,
            bridge,
        }
    }
    fn inspect(bytes: &[u8]) -> Result<DefinitionFields, D> {
        let (kind, mut input) = Self::frame_payload(bytes)?;
        let identity =
            SignalDefinitionTransitionIdentity::from_recorded(input.owner()?, input.number()?);
        let branch = input.branch()?;
        let predecessor = match input.byte()? {
            0 => None,
            1 => Some(input.definition()?),
            _ => return Err(D::Malformed),
        };
        if identity.ordinal() == 0 {
            return Err(D::Malformed);
        }
        if identity.owner() != branch.owner()
            || predecessor.is_some_and(|p| p.identity().owner() != identity.owner())
        {
            return Err(D::ForeignOwner);
        }
        let topology = if kind == MATERIALIZED_DEFINITION {
            Some(ImageRanges::read(&mut input, branch)?)
        } else {
            if predecessor.is_none() {
                return Err(D::Malformed);
            }
            None
        };
        let count: usize = input.number()?.try_into().map_err(|_| D::SizeLimit)?;
        if count > input.bytes.len() / 80 {
            return Err(D::Malformed);
        }
        let start = input.position;
        let mut previous = None;
        for _ in 0..count {
            let row = input.conditional_definition()?;
            if row.node().branch().owner() != identity.owner() {
                return Err(D::ForeignOwner);
            }
            if row.node().branch() != branch {
                return Err(D::ForeignBranch);
            }
            if previous.is_some_and(|node| node >= row.node()) {
                return Err(D::Malformed);
            }
            previous = Some(row.node());
        }
        let conditional = start..input.position;
        let bridge_bytes = input.blob()?;
        if bridge_bytes.len() > 16 << 20 {
            return Err(D::SizeLimit);
        }
        let bridge = (input.position - bridge_bytes.len())..input.position;
        input.finish()?;
        Ok(DefinitionFields {
            identity,
            branch,
            predecessor,
            topology,
            conditional,
            bridge,
        })
    }
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub const fn identity(&self) -> SignalDefinitionTransitionIdentity {
        self.identity
    }
    pub const fn branch(&self) -> DurableSignalBranchIdentity {
        self.branch
    }
    pub const fn predecessor(&self) -> Option<SignalDefinitionTransitionReference> {
        self.predecessor
    }
    /// The graph and runtime bodies when this transition owns them.
    pub fn materialized_topology(&self) -> Option<SignalDefinitionTopology> {
        let ranges = self.topology.as_ref()?;
        Some(SignalDefinitionTopology {
            graph: SignalAuthoredImage::from_frame_bytes(
                self.bytes.clone(),
                ranges.image.clone(),
                self.branch,
            ),
            runtime: SignalRuntimeAuthoredImage::from_frame_bytes(
                self.bytes.clone(),
                ranges.runtime.clone(),
                self.branch,
            ),
        })
    }

    pub(crate) fn inherits_topology(&self) -> bool {
        self.topology.is_none()
    }

    pub(super) fn frame_payload(bytes: &[u8]) -> Result<(u32, frame::Reader<'_>), D> {
        let (kind, input) = frame::typed_payload(bytes, frame::SIGNAL_OWNER_FRAME_MAXIMUM_BYTES)?;
        match kind {
            MATERIALIZED_DEFINITION | INHERITED_DEFINITION => Ok((kind, input)),
            _ => Err(D::Malformed),
        }
    }

    pub fn conditional_occurrences(
        &self,
    ) -> impl ExactSizeIterator<Item = DurableSignalConditionalDefinitionOccurrence> + '_ {
        super::fork_projection::conditional_occurrences(self.conditional_bytes())
    }

    pub(super) fn conditional_bytes(&self) -> &[u8] {
        &self.bytes.bytes()[self.conditional.clone()]
    }
    pub fn bridge_bytes(&self) -> &[u8] {
        &self.bytes.bytes()[self.bridge.clone()]
    }
    pub(crate) fn bridge_section(&self) -> SignalBridgeAuthoredSection {
        SignalBridgeAuthoredSection {
            bytes: self.bytes.clone(),
            range: self.bridge.clone(),
        }
    }
    pub fn reference(&self) -> SignalDefinitionTransitionReference {
        SignalDefinitionTransitionReference::from_recorded(self.identity, self.digest)
    }
}
struct DefinitionFields {
    identity: SignalDefinitionTransitionIdentity,
    branch: DurableSignalBranchIdentity,
    predecessor: Option<SignalDefinitionTransitionReference>,
    topology: Option<ImageRanges>,
    conditional: Range<usize>,
    bridge: Range<usize>,
}
#[derive(Clone, Debug)]
struct ImageRanges {
    image: Range<usize>,
    runtime: Range<usize>,
}

impl ImageRanges {
    fn read(input: &mut frame::Reader<'_>, branch: DurableSignalBranchIdentity) -> Result<Self, D> {
        let image_bytes = input.blob()?;
        let image = (input.position - image_bytes.len())..input.position;
        let image_branch = super::authored_image::validate_bytes(image_bytes).map_err(D::Image)?;
        let runtime_bytes = input.blob()?;
        let runtime = (input.position - runtime_bytes.len())..input.position;
        let runtime_branch =
            super::authored_image::validate_runtime_bytes(runtime_bytes).map_err(D::Image)?;
        if image_branch.owner() != branch.owner() || runtime_branch.owner() != branch.owner() {
            return Err(D::ForeignOwner);
        }
        if image_branch != branch || runtime_branch != branch {
            return Err(D::ForeignBranch);
        }
        Ok(Self { image, runtime })
    }
}

/// Immutable authored topology carried by a materialized definition. A fork
/// uses the original body's local slot and generation coordinates.
#[derive(Clone, Debug)]
pub struct SignalDefinitionTopology {
    graph: SignalAuthoredImage,
    runtime: SignalRuntimeAuthoredImage,
}

impl SignalDefinitionTopology {
    pub fn graph(&self) -> &SignalAuthoredImage {
        &self.graph
    }

    pub fn runtime(&self) -> &SignalRuntimeAuthoredImage {
        &self.runtime
    }
}

impl worth_foundational::facade::DurableArtifactRetention for SignalDefinitionTransitionArtifact {
    const RETENTION_CLASS: worth_foundational::facade::RetentionClass =
        worth_foundational::facade::RetentionClass::Authoritative;
}
