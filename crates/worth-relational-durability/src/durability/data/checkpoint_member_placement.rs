//! Custody of newly encoded Complete checkpoint members.
use super::{RelationalCheckpointMember, RelationalNativeCheckpointCaptureDenial as Denial};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;

/// Where one capture puts newly encoded payloads.
pub enum RelationalCheckpointMemberPlacement<'sink> {
    /// The capture owns the payloads until publication.
    Retained,
    /// The capture lends one payload at a time and keeps its locator.
    Streamed(&'sink mut dyn RelationalCheckpointMemberSink),
}

/// Physical placement required by a checkpoint member.
pub enum RelationalCheckpointMemberKind {
    Permanent,
    Isolated,
}

/// A destination that stages one complete member before returning.
pub trait RelationalCheckpointMemberSink {
    /// Takes ownership of the bytes and makes them durable outside any selected
    /// checkpoint. A refusal leaves the destination responsible for cleanup.
    fn place(
        &mut self,
        kind: RelationalCheckpointMemberKind,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), RelationalCheckpointMemberRefusal>;
}

/// The destination refused placement and kept its cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelationalCheckpointMemberRefusal;

impl RelationalCheckpointMemberPlacement<'_> {
    pub(crate) fn place(
        &mut self,
        kind: RelationalCheckpointMemberKind,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<RelationalCheckpointMember, Denial> {
        match self {
            Self::Retained => Ok(RelationalCheckpointMember::New { locator, bytes }),
            Self::Streamed(sink) => {
                request
                    .consult()
                    .map_err(|cause| Denial::Request(cause.into()))?;
                sink.place(kind, locator, bytes)
                    .map_err(|_| Denial::MemberPlacement)?;
                request
                    .consult()
                    .map_err(|cause| Denial::Request(cause.into()))?;
                Ok(RelationalCheckpointMember::Placed { locator })
            }
        }
    }
}
