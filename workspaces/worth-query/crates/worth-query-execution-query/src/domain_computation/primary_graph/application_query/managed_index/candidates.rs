//! Output-sized source-slot selection, with the provider's rank when present.
use super::{
    source_rows::SourceImageView, WorthQueryManagedIndexControl, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexSourceSlot as Slot, WorthQueryManagedIndexStop as Stop,
};
use crate::domain_computation::primary_graph::access_strategy::ordered_storage;
use worth_execution::{
    ExecutionArray, ExecutionOrderedMap, ExecutionRequest, ExecutionRequestArrayBuilder,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CandidateOrder {
    Canonical,
    Bm25,
}

enum CandidateBuffer {
    Canonical(ExecutionOrderedMap<Slot, ()>),
    Bm25(ExecutionArray<Slot>),
}

/// Candidate source slots. Final ordinary projection and disclosure remain authoritative.
pub struct WorthQueryManagedIndexCandidateWriter<'a> {
    image: SourceImageView<'a>,
    selected: CandidateBuffer,
    execution: ExecutionRequest<'a, 'a>,
    control: &'a WorthQueryManagedIndexControl<'a>,
}
impl<'a> WorthQueryManagedIndexCandidateWriter<'a> {
    pub(crate) fn allocate<S, I>(
        execution: &ExecutionRequest<'a, 'a>,
        source: &WorthQueryManagedIndexSourceRows<'a, S, I>,
        control: &'a WorthQueryManagedIndexControl<'a>,
    ) -> Result<Self, Stop>
    where
        S: worth_query_declaration::facade::application_schema::ApplicationSchema,
        I: worth_query_declaration::facade::application_query::ApplicationManagedIndexBinding<S>,
    {
        control.poll()?;
        Ok(Self {
            image: source.image(),
            selected: CandidateBuffer::Canonical(ExecutionOrderedMap::default()),
            execution: *execution,
            control,
        })
    }
    pub fn emit(&mut self, slot: Slot) -> Result<(), Stop> {
        let CandidateBuffer::Canonical(selected) = &mut self.selected else {
            return Err(self.control.refuse(Stop::MembershipUnavailable));
        };
        self.control.checkpoint(1)?;
        self.image.validate_slot(slot, self.control)?;
        ordered_storage::lookup(self.control, selected.len(), size_of::<Slot>())?;
        if !selected.contains_key(&slot) {
            ordered_storage::insert(selected, &slot, &(), &self.execution, self.control)?;
        }
        self.control.poll()
    }

    /// Preserve the unique hit sequence already ordered by the BM25 engine.
    pub(crate) fn emit_bm25(
        &mut self,
        slots: impl ExactSizeIterator<Item = Slot>,
    ) -> Result<(), Stop> {
        if !matches!(&self.selected, CandidateBuffer::Canonical(slots) if slots.is_empty()) {
            return Err(self.control.refuse(Stop::MembershipUnavailable));
        }
        let mut ranked = ExecutionRequestArrayBuilder::allocate(self.execution, slots.len())
            .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        for slot in slots {
            self.control.checkpoint(1)?;
            self.image.validate_slot(slot, self.control)?;
            ranked
                .push(slot)
                .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        }
        let ranked = ranked
            .seal()
            .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        self.control.poll()?;
        self.selected = CandidateBuffer::Bm25(ranked);
        Ok(())
    }

    pub(crate) fn finish(
        self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(ExecutionArray<Slot>, CandidateOrder), Stop> {
        self.control.poll()?;
        let canonical = match self.selected {
            CandidateBuffer::Canonical(canonical) => canonical,
            CandidateBuffer::Bm25(ranked) => return Ok((ranked, CandidateOrder::Bm25)),
        };
        let mut selected = ExecutionRequestArrayBuilder::allocate(*execution, canonical.len())
            .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        for slot in canonical.keys().copied() {
            self.control.checkpoint(1)?;
            selected
                .push(slot)
                .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        }
        let selected = selected
            .seal()
            .map_err(|cause| self.control.refuse(Stop::Storage(cause)))?;
        self.control.poll()?;
        Ok((selected, CandidateOrder::Canonical))
    }
    pub fn len(&self) -> usize {
        match &self.selected {
            CandidateBuffer::Canonical(slots) => slots.len(),
            CandidateBuffer::Bm25(slots) => slots.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
