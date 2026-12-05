//! A mixed original retains its exact predecessor and complete successor images.
use super::{
    framing::{self, Section},
    BridgeAuthoredSectionDenial as Denial, BridgePlannedDefinitionLeg,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational::facade::BoundaryProtocolVersion;
use worth_signal::facade::durability::{SignalAuthoredImage, SignalRuntimeAuthoredImage};

const MAXIMUM_BYTES: usize = 48 << 10;
pub(super) const PROGRAMME_LEG_VERSION: BoundaryProtocolVersion = BoundaryProtocolVersion::new(1);

#[derive(Clone, Debug)]
pub struct BridgePlannedProgrammeLeg {
    bytes: ExecutionImmutableBytes,
    predecessor: [u8; 32],
    image: SignalAuthoredImage,
    runtime: SignalRuntimeAuthoredImage,
}

impl BridgePlannedProgrammeLeg {
    pub(in crate::conditional_execution) fn capture(
        execution: &ExecutionRequest<'_, '_>,
        predecessor: [u8; 32],
        image: SignalAuthoredImage,
        runtime: SignalRuntimeAuthoredImage,
    ) -> Result<Self, Denial> {
        if image.branch() != runtime.branch() {
            return Err(Denial::ForeignBranch);
        }
        let bytes = framing::encode_section(Section::PlannedProgrammeLeg, execution, &mut |out| {
            out.blob(&predecessor)?;
            out.blob(image.as_bytes())?;
            out.blob(runtime.as_bytes())
        })?;
        if bytes.bytes().len() > MAXIMUM_BYTES {
            return Err(Denial::SizeLimit);
        }
        Ok(Self {
            bytes,
            predecessor,
            image,
            runtime,
        })
    }

    fn readmit(execution: &ExecutionRequest<'_, '_>, bytes: &[u8]) -> Result<Self, Denial> {
        if bytes.len() > MAXIMUM_BYTES {
            return Err(Denial::SizeLimit);
        }
        framing::work(execution, bytes.len())?;
        let mut input = framing::payload_section(Section::PlannedProgrammeLeg, bytes)?;
        let predecessor = input.blob()?.try_into().map_err(|_| Denial::Malformed)?;
        let image = SignalAuthoredImage::readmit_bytes(execution, input.blob()?)
            .map_err(Denial::SignalImage)?;
        let runtime = SignalRuntimeAuthoredImage::readmit_bytes(execution, input.blob()?)
            .map_err(Denial::SignalImage)?;
        input.finish()?;
        if image.branch() != runtime.branch() {
            return Err(Denial::ForeignBranch);
        }
        Ok(Self {
            bytes: framing::copy(execution, bytes)?,
            predecessor,
            image,
            runtime,
        })
    }

    pub fn selects(
        &self,
        definition: &worth_signal::facade::durability::SignalDefinitionTransitionArtifact,
    ) -> bool {
        self.image.branch() == definition.branch()
            && definition.materialized_topology().is_some_and(|topology| {
                self.image.as_bytes() == topology.graph().as_bytes()
                    && self.runtime.as_bytes() == topology.runtime().as_bytes()
            })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }
    pub(in crate::conditional_execution) fn source(&self) -> [u8; 32] {
        self.predecessor
    }
    pub(in crate::conditional_execution) fn image(&self) -> &SignalAuthoredImage {
        &self.image
    }
    pub(in crate::conditional_execution) fn runtime(&self) -> &SignalRuntimeAuthoredImage {
        &self.runtime
    }
}

#[derive(Clone, Debug)]
pub enum BridgePlannedSignalLeg {
    Definition(BridgePlannedDefinitionLeg),
    Programme(BridgePlannedProgrammeLeg),
}
impl PartialEq for BridgePlannedSignalLeg {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}
impl Eq for BridgePlannedSignalLeg {}

impl BridgePlannedSignalLeg {
    pub fn readmit_bytes(
        execution: &ExecutionRequest<'_, '_>,
        bytes: &[u8],
    ) -> Result<Self, Denial> {
        let magic = bytes.get(..8).ok_or(Denial::Malformed)?;
        if magic == Section::PlannedProgrammeLeg.magic() {
            BridgePlannedProgrammeLeg::readmit(execution, bytes).map(Self::Programme)
        } else if magic == Section::PlannedDefinitionLeg.magic() {
            BridgePlannedDefinitionLeg::readmit_bytes(execution, bytes).map(Self::Definition)
        } else {
            Err(Denial::Malformed)
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Definition(leg) => leg.as_bytes(),
            Self::Programme(leg) => leg.as_bytes(),
        }
    }
}
