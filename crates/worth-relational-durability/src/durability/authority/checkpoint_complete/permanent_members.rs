//! Records permanent member locators as Complete encoders emit their bytes.
use crate::durability::checkpoint_history::payload::{insert, CanonicalPayloads};
use crate::durability::data::{
    RelationalCheckpointMember as Member, RelationalCheckpointMemberKind as Kind,
    RelationalCheckpointMemberPlacement, RelationalNativeCheckpointCaptureDenial as Denial,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::array_capture_stop;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator as Locator;
use worth_relational_storage::internal_port::storage::{
    data::RelationalStorageUnavailableCause as Cause,
    residency::chunked::member_io::ChunkMemberSink,
};

pub(super) struct PermanentMembers<'capture, 'sink, 'request, 'authority> {
    members: &'capture mut CanonicalPayloads,
    placement: &'capture mut RelationalCheckpointMemberPlacement<'sink>,
    request: ExecutionRequest<'request, 'authority>,
    page_refusal: Option<Denial>,
}

impl<'capture, 'sink, 'request, 'authority>
    PermanentMembers<'capture, 'sink, 'request, 'authority>
{
    pub(super) fn new(
        members: &'capture mut CanonicalPayloads,
        placement: &'capture mut RelationalCheckpointMemberPlacement<'sink>,
        request: ExecutionRequest<'request, 'authority>,
    ) -> Self {
        Self {
            members,
            placement,
            request,
            page_refusal: None,
        }
    }

    pub(super) fn emit(
        &mut self,
        locator: Locator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), Denial> {
        self.record(Member::New { locator, bytes })
    }

    pub(super) fn contains(&self, locator: &Locator) -> bool {
        self.members.contains_key(locator)
    }

    pub(super) fn record(&mut self, member: Member) -> Result<(), Denial> {
        if self.contains(&member.locator()) {
            return Ok(());
        }
        let member = match member {
            Member::New { locator, bytes } => {
                self.placement
                    .place(Kind::Permanent, locator, bytes, &self.request)?
            }
            member => member,
        };
        insert(self.members, &member, &self.request)
    }

    /// Page builders report a storage cause. Preserve the original capture
    /// denial at the point that resumes from the builder.
    pub(super) fn page_result<T>(&mut self, result: Result<T, Denial>) -> Result<T, Denial> {
        match self.page_refusal.take() {
            Some(refusal) => Err(refusal),
            None => result,
        }
    }
}

impl ChunkMemberSink for PermanentMembers<'_, '_, '_, '_> {
    fn put(&mut self, locator: Locator, bytes: Vec<u8>) -> Result<(), Cause> {
        let emitted = (|| {
            if self.contains(&locator) {
                return Ok(());
            }
            let mut output = ExecutionRequestArrayBuilder::allocate(self.request, bytes.len())
                .map_err(array_capture_stop)?;
            output
                .extend_from_slice(&bytes)
                .map_err(array_capture_stop)?;
            self.emit(
                locator,
                output.seal_immutable_bytes().map_err(array_capture_stop)?,
            )
        })();
        emitted.map_err(|refusal| {
            self.page_refusal = Some(refusal);
            Cause::SourceUnavailable
        })
    }
}

impl worth_relational_storage::internal_port::storage::residency::checkpoint_capture::complete::CompleteRegionMemberSink
    for PermanentMembers<'_, '_, '_, '_>
{
    fn emit(&mut self, locator: Locator, bytes: ExecutionImmutableBytes) -> Result<(), Denial> {
        PermanentMembers::emit(self, locator, bytes)
    }
}
