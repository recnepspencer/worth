use super::codec::Write;
use super::{SignalAuthoredImageDenial as Denial, SIGNAL_AUTHORED_IMAGE_VERSION};
use worth_execution::{
    charge_framed_bytes, encode_framed_array, inspect_framed_envelope, ExecutionImmutableBytes,
    ExecutionRequest, FramedEnvelopeError, FramedEnvelopeSpec, FRAMED_ENVELOPE_HEADER_BYTES,
};
use worth_foundational::facade::{
    BoundaryProtocolCompatibilityWindow, BoundaryProtocolVersion, DurableSignalBranchIdentity,
};

const MAXIMUM: usize = 64 << 20;
const ASPECTS: u32 = crate::data::aspect::MAX_ASPECTS as u32;

pub(crate) enum AuthoredSectionKind {
    Graph,
    Runtime,
    PlannedDefinition,
}

impl AuthoredSectionKind {
    fn spec(self) -> FramedEnvelopeSpec {
        FramedEnvelopeSpec {
            magic: match self {
                Self::Graph => *b"WSIGAUTH",
                Self::Runtime => *b"WSIGCONF",
                Self::PlannedDefinition => *b"WSIGPDEF",
            },
            supported_versions: const { &[SIGNAL_AUTHORED_IMAGE_VERSION.get()] },
            max_payload_bytes: (MAXIMUM - FRAMED_ENVELOPE_HEADER_BYTES) as u64,
        }
    }
}

pub(crate) fn encode(
    kind: AuthoredSectionKind,
    branch: DurableSignalBranchIdentity,
    execution: &ExecutionRequest<'_, '_>,
    emit: &mut dyn FnMut(&mut Write<'_>) -> Result<(), Denial>,
) -> Result<ExecutionImmutableBytes, Denial> {
    encode_framed_array(
        kind.spec(),
        SIGNAL_AUTHORED_IMAGE_VERSION.get(),
        execution,
        |sink| {
            sink(&ASPECTS.to_le_bytes())?;
            let mut output = Write::new(branch, sink);
            output.prefix()?;
            emit(&mut output)
        },
        Denial::Backing,
    )
    .map(|array| array.into_immutable_bytes())
}

pub(super) fn payload(kind: AuthoredSectionKind, bytes: &[u8]) -> Result<&[u8], Denial> {
    if bytes.len() > MAXIMUM {
        return Err(Denial::SizeLimit);
    }
    let (_, payload) = inspect_framed_envelope(kind.spec(), bytes, |_| Ok::<_, Denial>(()))?;
    let (profile, payload) = payload.split_at_checked(4).ok_or(Denial::Malformed)?;
    let recorded_aspects = u32::from_le_bytes(profile.try_into().unwrap());
    if recorded_aspects != ASPECTS {
        return Err(Denial::StorageProfileMismatch {
            recorded_aspects,
            supported_aspects: ASPECTS,
        });
    }
    Ok(payload)
}

pub(crate) fn admit_work(execution: &ExecutionRequest<'_, '_>, bytes: usize) -> Result<(), Denial> {
    charge_framed_bytes(execution, bytes).map_err(Denial::Request)
}

impl From<FramedEnvelopeError> for Denial {
    fn from(error: FramedEnvelopeError) -> Self {
        match error {
            FramedEnvelopeError::Execution(cause) => Self::Request(cause),
            FramedEnvelopeError::ChecksumMismatch => Self::ChecksumMismatch,
            FramedEnvelopeError::PayloadTooLarge { .. } | FramedEnvelopeError::Allocation => {
                Self::SizeLimit
            }
            FramedEnvelopeError::UnsupportedVersion { found } => {
                BoundaryProtocolVersion::try_new(found)
                    .ok()
                    .and_then(|found| {
                        BoundaryProtocolCompatibilityWindow::inclusive(
                            SIGNAL_AUTHORED_IMAGE_VERSION,
                            SIGNAL_AUTHORED_IMAGE_VERSION,
                        )
                        .admit(found)
                        .err()
                    })
                    .map_or(Self::Malformed, Self::UnsupportedVersion)
            }
            _ => Self::Malformed,
        }
    }
}
