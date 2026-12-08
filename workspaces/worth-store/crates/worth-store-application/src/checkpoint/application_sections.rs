//! Joint capture of the application-owned sections in a Store checkpoint.
use super::{owner::HomeCheckpointOwner, ApplicationHomeCheckpointDenial as Denial};
use crate::{EncodedHomeFrame, QueryJournalStreamId};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::PreparedWorldCheckpoint;
use worth_store::physical_runtime::{OrderedJournalResolution, ServingPhysicalRuntime};
use worth_store_ordered_journal::facade::OrderedJournalName;

pub(super) enum ApplicationSections {
    Empty,
    Captured(EncodedHomeFrame, EncodedHomeFrame),
}

impl ApplicationSections {
    pub(super) fn bytes(&self) -> (&[u8], &[u8]) {
        match self {
            Self::Empty => (&[], &[]),
            Self::Captured(forks, custody) => (&forks.bytes, &custody.bytes),
        }
    }
}

pub(super) fn capture(
    serving: &ServingPhysicalRuntime,
    owner: &HomeCheckpointOwner,
    world: &PreparedWorldCheckpoint,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<ApplicationSections, Denial> {
    let Some(sections) = owner.application_sections.get() else {
        // Standalone World can checkpoint only while neither application stream
        // has an original that requires the application's semantic owner.
        for stream in [
            QueryJournalStreamId::Forks,
            QueryJournalStreamId::BranchCustody,
        ] {
            let name = OrderedJournalName::new(stream.durable_name()).expect("registered stream");
            let journal = serving
                .ordered_journal(name)
                .map_err(|_| Denial::ApplicationSectionsUnavailable)?;
            if !matches!(
                journal.resolve(1, [0; 32]),
                Ok(OrderedJournalResolution::NotCommitted { head: 0 })
            ) {
                return Err(Denial::ApplicationSectionsUnavailable);
            }
        }
        return Ok(ApplicationSections::Empty);
    };
    let forks = sections.capture_forks(execution).map_err(Denial::Forks)?;
    let custody = sections
        .capture_branch_custody(world, execution)
        .map_err(Denial::BranchCustody)?;
    if forks.bytes.is_empty() || custody.bytes.is_empty() {
        return Err(Denial::ApplicationSectionsUnavailable);
    }
    Ok(ApplicationSections::Captured(forks, custody))
}
