//! Select and acknowledge the Native checkpoint for global rows.
use super::DirectoryGlobalRelationalWorld;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_store::physical_runtime::*;
use worth_store_relational::{
    PreparedRelationalSection, RelationalSectionCheckpointDenial,
    GLOBAL_RELATIONAL_CHECKPOINT_ANCHOR,
};

#[derive(Debug)]
pub enum GlobalDirectoryCheckpointDenial {
    Busy,
    Execution(WorkCeilingDenial),
    Unavailable(AnchoredRecordsDenial),
    Read(AnchoredRecordReadFailure),
    Native(RelationalSectionCheckpointDenial),
    Publication(AnchoredRecordPublicationFailure),
}

pub(super) struct GlobalCheckpointState {
    covered: u64,
    pending: Option<Pending>,
}

struct Pending {
    native: PreparedRelationalSection,
    predecessor: Option<AnchoredRecord>,
    selected: bool,
}

impl GlobalCheckpointState {
    pub(super) const fn new(covered: u64) -> Self {
        Self {
            covered,
            pending: None,
        }
    }
}

type Denial = GlobalDirectoryCheckpointDenial;

impl DirectoryGlobalRelationalWorld {
    pub(crate) fn covered_position(&self) -> Option<u64> {
        self.checkpoint.try_lock().ok().map(|state| state.covered)
    }

    pub fn checkpoint(&self, request: &ExecutionRequest<'_, '_>) -> Result<u64, Denial> {
        request.consult().map_err(Denial::Execution)?;
        let mut state = self.checkpoint.try_lock().map_err(|_| Denial::Busy)?;
        let records = self
            .serving
            .anchored_records()
            .map_err(Denial::Unavailable)?;
        if state.pending.is_none() {
            let predecessor = records.read(anchor(), 1 << 30).map_err(Denial::Read)?;
            let native = self
                .section
                .prepare_checkpoint(request, |policy| {
                    self.world.capture_checkpoint(request, policy)
                })
                .map_err(Denial::Native)?;
            if let Some(predecessor) = &predecessor {
                native
                    .validate_previous(predecessor.bytes())
                    .map_err(Denial::Native)?;
            }
            native.validate_publication().map_err(Denial::Native)?;
            state.pending = Some(Pending {
                native,
                predecessor,
                selected: false,
            });
        }
        let pending = state
            .pending
            .as_mut()
            .expect("the checkpoint attempt is retained");
        if !pending.selected {
            let receipt = pending.publish(&records, request)?;
            let subject = pending
                .native
                .publication_subject()
                .expect("validated capture")
                .clone();
            self.selection.select(subject, receipt);
            pending.selected = true;
        }
        request
            .run_native_with_checkpoint(|context| {
                pending.native.acknowledge_selected(request, context)
            })
            .map_err(Denial::Execution)?
            .0
            .map_err(Denial::Native)?;
        state.covered = pending.native.covered().0;
        state.pending = None;
        self.selection.clear();
        Ok(state.covered)
    }
}

impl Pending {
    fn publish(
        &self,
        records: &AnchoredRecords<'_>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<AnchoredRecordMembership, Denial> {
        request.consult().map_err(Denial::Execution)?;
        let previous = self
            .predecessor
            .as_ref()
            .map_or(&[][..], AnchoredRecord::members);
        let generation = self
            .predecessor
            .as_ref()
            .map_or(0, |value| value.version().generation());
        let (members, _custody) = self
            .native
            .prepare_members(previous, request)
            .map_err(Denial::Native)?;
        let published = records
            .publish(
                AnchoredRecordPublication::new(
                    anchor(),
                    generation,
                    self.native.bytes().to_vec(),
                    crate::open::physical_admission::placement(),
                    PhysicalMutationDeadline::after_milliseconds(30_000)
                        .expect("fixed positive deadline"),
                )
                .with_members(members),
            )
            .map_err(Denial::Publication)?;
        Ok(match published {
            AnchoredRecordPublished::Published(receipt)
            | AnchoredRecordPublished::AlreadyPublished(receipt) => receipt,
        })
    }
}

fn anchor() -> AnchoredRecordName {
    AnchoredRecordName::new(GLOBAL_RELATIONAL_CHECKPOINT_ANCHOR)
        .expect("closed global checkpoint anchor")
}
