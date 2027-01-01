use super::{DerivedReads, EntityId, ProducerDefect, ProducerStop, SchemaAspectId, Value};

impl DerivedReads<'_, '_> {
    /// The tracked address and ordered member range of this invocation.
    pub fn group_subject(&mut self) -> Result<(EntityId, Vec<Value>, Vec<EntityId>), ProducerStop> {
        let subject = self.subject;
        let groups = self.schema.groups();
        let group = groups
            .map(|(_, g)| g)
            .find(|g| g.table() == subject.table());
        let (Some(group), Some(owner)) = (group, self.subject_discloser()?) else {
            return Err(self.defect(ProducerDefect::MissingRow));
        };
        let Some(key) = self.get(subject, group.key)? else {
            return Err(self.defect(ProducerDefect::MissingRow));
        };
        let mut members = Vec::new();
        self.scan_keys(&group.members(subject).items_range(), |at, _| {
            members.push(at.item())
        })?;
        if members.is_empty() {
            return Err(self.defect(ProducerDefect::MissingRow));
        }
        Ok((owner, key.to_vec(), members))
    }
}

impl DerivedReads<'_, '_> {
    /// Observe the whole address, including a miss. Only the complete
    /// prefix installed by a settled predecessor can answer a reduction.
    pub fn read_reduction<S: worth_value::WorthSummary>(
        &mut self,
        aspect: SchemaAspectId,
        owner: EntityId,
        key: &[Value],
    ) -> Result<S, ProducerStop> {
        use crate::regions::{Extent, Lane, RowRegion};
        let schema = self.schema;
        let (Ok(plan), Ok(slot), Some(reduce)) = (
            schema.reduction(aspect),
            schema.group_slot(aspect),
            self.reduce,
        ) else {
            return Err(self.defect(ProducerDefect::Undeclared));
        };
        if self.subject_scope()? != owner {
            return Err(self.defect(ProducerDefect::OutsideClass));
        }
        if plan.fingerprint != S::FINGERPRINT.wire_tag()
            || plan.keys != key.len()
            || !schema.completed_before(aspect, self.output)
        {
            return Err(self.out_of_order());
        }
        for &source in &plan.sources {
            self.admit_fields(source)?;
        }
        let key = super::super::key_bytes(key).map_err(|_| self.defect(ProducerDefect::Codec))?;
        let region = RowRegion::whole(Lane::Global(aspect), Extent::Reduction(owner, key.clone()));
        let read = self.reads.region(self.source, region);
        self.record(read)?;
        let bytes =
            reduce(slot, owner, &key).map_err(|e| self.fault(e, ProducerDefect::OutOfOrder))?;
        worth_value::decode_admitted(&bytes, worth_value::DecodeBudget::STORED)
            .map_err(|_| self.defect(ProducerDefect::Codec))
    }
}
