//! One opaque shared owner retains the actual Home read through both runtimes.
use worth_store_ordered_journal::facade::OrderedJournalName;
mod native_anchor;
mod native_prefix;
mod read;
use super::{ApplicationHomeCheckpointDenial as Denial, SelectedHomeManifest};
use std::sync::{Arc, Mutex};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_store::physical_runtime::*;

#[derive(Clone)]
pub(crate) struct SelectedHomeSource {
    backing: Arc<SelectedHomeSourceBacking>,
}
struct SelectedHomeSourceBacking {
    cut: Mutex<HomeReadCut>,
    _funding: Option<ExecutionMemoryReservation>,
}
struct HomeReadCut {
    reader: Option<PhysicalRecordReader>,
    selected: Option<VerifiedHomeRead>,
}
struct VerifiedHomeRead {
    membership: AnchoredRecordReadMembership,
    bytes: worth_execution::ExecutionImmutableBytes,
    expanded: Option<worth_execution::ExecutionImmutableBytes>,
}
impl SelectedHomeSource {
    pub(crate) fn capture(
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let layout = std::alloc::Layout::new::<[usize; 2]>()
            .extend(std::alloc::Layout::new::<SelectedHomeSourceBacking>())
            .map_err(|_| Denial::SizeLimit)?
            .0
            .pad_to_align();
        let funding = request
            .reserve_retained_memory(u64::try_from(layout.size()).map_err(|_| Denial::SizeLimit)?)
            .map_err(Denial::Execution)?;
        let reader = protect_checkpoint_read(serving, request)?;
        Ok(Self {
            backing: Arc::new(SelectedHomeSourceBacking {
                cut: Mutex::new(HomeReadCut {
                    reader: Some(reader),
                    selected: None,
                }),
                _funding: funding,
            }),
        })
    }
    pub(crate) fn selected_world_region(
        &self,
        serving: &ServingPhysicalRuntime,
        owner: Option<&crate::checkpoint::owner::HomeCheckpointOwner>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<(
            worth_execution::ExecutionImmutableBytes,
            std::ops::Range<usize>,
        )>,
        Denial,
    > {
        let mut cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        if cut.selected.is_none()
            && let Some(cached) = owner.and_then(|o| o.cached_world_section())
        {
            request.consult().map_err(Denial::Execution)?;
            let records = serving.anchored_records().map_err(Denial::Unavailable)?;
            let reader = cut.reader.as_ref().ok_or(Denial::ReadSourceBusy)?;
            let anchor = AnchoredRecordName::new(crate::registry::CHECKPOINT_ANCHOR)
                .expect("closed Home anchor");
            match records
                .open_payload_from(reader, request, anchor, 1 << 30)
                .map_err(read::anchor_denial)?
            {
                None => return Ok(None),
                Some(stream)
                    if cached.matches(
                        stream.observed_generation(),
                        stream.payload_bytes(),
                        stream.observed_payload_sha256(),
                    ) =>
                {
                    drop(stream);
                    return Ok(Some(cached.region()));
                }
                Some(_) => {}
            }
        }
        let manifest = read::selected(&mut cut, serving, request)?;
        if let (Some(manifest), Some(owner)) = (manifest.as_ref(), owner) {
            owner.cache_verified_world_section(manifest, request);
        }
        Ok(manifest.map(|m| m.world_region()))
    }
    pub(crate) fn selected(
        &self,
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<SelectedHomeManifest>, Denial> {
        self.selected_with_anchor_generation(serving, request)
            .map(|(manifest, _)| manifest)
    }
    pub(crate) fn selected_with_anchor_generation(
        &self,
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(Option<SelectedHomeManifest>, u64), Denial> {
        let mut cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        let manifest = read::selected(&mut cut, serving, request)?;
        let anchor_generation = cut.selected.as_ref().map_or(0, |read| {
            read.membership.membership().version().generation()
        });
        Ok((manifest, anchor_generation))
    }
    /// The Home anchor's current generation, 0 when absent, read through
    /// this source's reader without reading the manifest payload. Waits for
    /// the cut; a freshly captured source has no other holder.
    pub(crate) fn anchor_generation(
        &self,
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<u64, Denial> {
        let cut = self
            .backing
            .cut
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let records = serving.anchored_records().map_err(Denial::Unavailable)?;
        let reader = cut.reader.as_ref().ok_or(Denial::ReadSourceBusy)?;
        let anchor = AnchoredRecordName::new(crate::registry::CHECKPOINT_ANCHOR)
            .expect("closed Home anchor");
        Ok(records
            .open_payload_from(reader, request, anchor, 1 << 30)
            .map_err(read::anchor_denial)?
            .map_or(0, |stream| stream.observed_generation()))
    }
    pub(crate) fn journal_head(
        &self,
        serving: &ServingPhysicalRuntime,
        name: OrderedJournalName,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<u64, Denial> {
        request.consult().map_err(Denial::Execution)?;
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        let journal = serving
            .ordered_journal(name)
            .map_err(Denial::JournalUnavailable)?;
        if let Some(selected) = &cut.selected {
            journal.head_position_from_read(&selected.membership)
        } else {
            journal.head_position_from(cut.reader.as_ref().ok_or(Denial::ReadSourceBusy)?)
        }
        .map_err(Denial::JournalRead)
    }
    pub(crate) fn journal_payload(
        &self,
        serving: &ServingPhysicalRuntime,
        name: OrderedJournalName,
        position: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            OrderedJournalEntry,
            worth_execution::ExecutionImmutableBytes,
        ),
        Denial,
    > {
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        read::journal_payload(&cut, serving, name, position, 64 << 10, request)
    }
    pub(crate) fn signal_journal_payload(
        &self,
        serving: &ServingPhysicalRuntime,
        name: OrderedJournalName,
        position: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            OrderedJournalEntry,
            worth_execution::ExecutionImmutableBytes,
        ),
        Denial,
    > {
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        read::journal_payload(
            &cut,
            serving,
            name,
            position,
            worth_signal::facade::durability::SIGNAL_OWNER_FRAME_MAXIMUM_BYTES as u64,
            request,
        )
    }
    pub(crate) fn native_journal_payload(
        &self,
        serving: &ServingPhysicalRuntime,
        name: OrderedJournalName,
        position: u64,
        limit: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<worth_execution::ExecutionImmutableBytes, Denial> {
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        read::journal_payload(&cut, serving, name, position, limit, request).map(|(_, bytes)| bytes)
    }
    pub(crate) fn native_journal_prefix(
        &self,
        serving: &ServingPhysicalRuntime,
        name: OrderedJournalName,
        position: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<[u8; 10], Denial> {
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        native_prefix::read(&cut, serving, name, position, request)
    }
    pub(crate) fn native_initial_inputs(
        &self,
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<worth_execution::ExecutionImmutableBytes>, Denial> {
        let cut = self
            .backing
            .cut
            .try_lock()
            .map_err(|_| Denial::ReadSourceBusy)?;
        native_anchor::read(&cut, serving, request)
    }
}

pub(super) fn protect_checkpoint_read(
    serving: &ServingPhysicalRuntime,
    request: &ExecutionRequest<'_, '_>,
) -> Result<PhysicalRecordReader, Denial> {
    loop {
        request.consult().map_err(Denial::Execution)?;
        match serving.try_records_for_checkpoint(request) {
            Ok(reader) => return Ok(reader),
            Err(PhysicalCheckpointReadProtectionDenial::Busy) => std::thread::yield_now(),
            Err(PhysicalCheckpointReadProtectionDenial::Request(stop)) => {
                return Err(Denial::Execution(
                    worth_execution::WorkCeilingDenial::Stopped(stop),
                ));
            }
            Err(cause) => return Err(Denial::CheckpointReadProtection(cause)),
        }
    }
}
