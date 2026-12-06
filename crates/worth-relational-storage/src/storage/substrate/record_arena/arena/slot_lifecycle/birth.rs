//! A single birth/reuse algorithm installs only fully prepared metadata.
use super::*;
impl<K: RecordKind> RecordArena<K> {
    pub(in crate::internal_port::storage::substrate::record_arena::arena) fn write_reserved_slot_using(
        &mut self,
        init: SlotInit<K>,
        slot: usize,
        generation: u32,
        request: Option<&worth_execution::ExecutionRequest<'_, '_>>,
        prepare: &mut impl FnMut(K::Meta) -> Result<K::Meta, Cause>,
    ) -> Result<bool, MetadataWriteDenial> {
        if let Some(mut data) = self.current_slot_data(slot) {
            data.install_reused_slot_using(init, generation, request, prepare)?;
            return Ok(true);
        }
        self.append_reserved_slot_using(init, slot, generation, request, prepare)?;
        Ok(false)
    }

    fn append_reserved_slot_using(
        &mut self,
        init: SlotInit<K>,
        logical_slot: usize,
        generation: u32,
        request: Option<&worth_execution::ExecutionRequest<'_, '_>>,
        prepare: &mut impl FnMut(K::Meta) -> Result<K::Meta, Cause>,
    ) -> Result<(), MetadataWriteDenial> {
        let SlotInit {
            partition_id,
            kind_id,
            version_id,
            extra,
        } = init;
        let extra = crate::storage::substrate::StorageAllocation::new(extra);
        let metadata = K::metadata_for_create(kind_id, generation, version_id, extra.clone())
            .ok_or(MetadataWriteDenial::Invalid(
                "record extra cannot construct its native metadata",
            ))?;
        let metadata = prepare(metadata)?;
        // Each run of row columns is one write: its column nodes reserve
        // inside a single checkpoint instead of one per column. The slot
        // directory, history column and presence bits keep their own, so
        // every admission keeps its order and sees the same open controller.
        use crate::storage::substrate::node_memory::shared;
        if let Some(request) = request {
            self.slots
                .insert_for_request(logical_slot as u64, request)?;
        } else {
            self.slots.insert(logical_slot as u64)?;
        }
        shared(request, |scope| {
            self.partition_ids.push_value_in(partition_id, scope)?;
            self.generations.push_value_in(generation, scope)?;
            self.lifecycle
                .push_value_in(RecordLifecycleState::Live, scope)?;
            self.kind_ids.push_value_in(Some(kind_id), scope)
        })?;
        let input_memory = crate::storage::substrate::node_memory::reserve_for_request(
            request,
            crate::storage::substrate::node_memory::array::<K::Meta>(1),
        )?;
        let values = vec![metadata];
        let history = if let Some(request) = request {
            crate::storage::substrate::SharedColumn::from_dense_values_for_request(values, request)?
        } else {
            values.into()
        };
        drop(input_memory);
        shared(request, |scope| {
            self.metadata_history.push_value_in(history, scope)?;
            self.history_prefixes.push_value_in(None, scope)?;
            self.created_at.push_value_in(version_id, scope)?;
            self.retired_at.push_value_in(None, scope)?;
            self.extra.push_in(&mut Some(extra), scope)?;
            self.aspect_versions
                .push_value_in(Default::default(), scope)?;
            self.field_revisions
                .push_value_in(Some(Default::default()), scope)?;
            self.diagnostics_enrichment
                .push_value_in(std::collections::BTreeMap::new(), scope)
        })?;
        self.branch_pins.push(0);
        self.replay_pins.push(0);
        self.snapshot_pins.push(0);
        self.set_presence_bits_using(logical_slot, true, false, request)?;
        Ok(())
    }
}
