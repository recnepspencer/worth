use super::{
    d, denied, EarlierReads, EntityRef, Op, ProducerReads, Source, Unproduced, WorthEntity,
    WorthRelation,
};
use crate::produce::{fetch, reads::OTHER_DECLARATION, refusal};
use d::{FieldRef, FieldType, JoinEnd, ProducerDecl};
use worth_id::EntityId;
use worth_value::Value;

impl<C> ProducerReads<'_, C> {
    /// Read one placed field. The row kind fixes the handle even for a
    /// pair whose ends mix authored entities and witnessed rows.
    pub fn field<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        row: E::Ref,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced>
    where
        C: d::ReadsField<E, I>,
    {
        let Value::Entity(id) = row.to_value().map_err(refusal)? else {
            return Err(denied());
        };
        self.column::<E, T, I>(id, field, Op::Field(field.id()))
    }
    fn column<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        id: EntityId,
        field: FieldRef<E, T, I>,
        op: Op,
    ) -> Result<T, Unproduced> {
        self.call(op, Some(id), |source| {
            let layouts = match source {
                Source::Ordinary(r) => {
                    if r.inputs.declared.get(&id.table()) != Some(&E::END) {
                        return Err(source.refuse(OTHER_DECLARATION));
                    }
                    if T::CONTENT.labels && !r.inputs.labels.contains(&field.id()) {
                        return Err(r
                            .reads
                            .borrow_mut()
                            .refuse_standing("declare labels(Entity::FIELD) to read a label"));
                    }
                    &r.inputs.layouts
                }
                Source::Pair { inputs, .. } => &inputs.layouts,
                Source::Path { inputs, .. } => &inputs.layouts,
            };
            let layout = fetch::layout(layouts, E::ROW_NAME).map_err(refusal)?;
            if id.table() != layout.table || !layout.holds_fields_of::<E>() {
                return Err(source.refuse(OTHER_DECLARATION));
            }
            let slot = layout.slot(field.index()).map_err(refusal)?;
            let cell = match source {
                Source::Ordinary(r) => r.reads.borrow_mut().get(id, slot.aspect)?,
                Source::Pair {
                    reads,
                    right,
                    restricted,
                    ..
                } => reads.pair_field(*right, (id, slot.aspect), *restricted)?,
                Source::Path { reads, .. } => reads.path_field(id, slot.aspect)?,
            };
            let value = slot
                .value(cell.as_deref().unwrap_or_default())
                .map_err(refusal)?;
            if let (Source::Path { references, .. }, Some(Value::Entity(target))) =
                (source, value.as_ref())
            {
                references.insert(*target);
            }
            T::read_slot(value.as_ref(), field.name()).map_err(refusal)
        })
    }
    /// The settled result, independently of permission to inspect its source.
    pub fn evaluated<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, d::FormulaField<T>, I>,
    ) -> Result<Option<T>, Unproduced>
    where
        C: d::EvaluatesField<E, I>,
    {
        self.ordinary(Op::Evaluates(field.id()), Some(id.id()), |r| {
            let aspect = *r
                .layout(id)?
                .evaluated
                .get(&field.index())
                .ok_or_else(denied)?;
            let cell = r.reads.borrow_mut().get(id.id(), aspect)?;
            fetch::projected(cell.as_deref().and_then(|v| v.first()))
        })
    }
    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced>
    where
        C: d::ReadsLinked<(R,), I>,
    {
        let input = ProducerDecl::linked_field::<R, T, I>(field);
        self.call(Op::link(&input), Some(from.id()), |s| {
            let find = |links: &[fetch::Link]| {
                links
                    .iter()
                    .find(|(d, _)| *d == input)
                    .map(|(_, l)| *l)
                    .ok_or_else(denied)
            };
            let value = match s {
                Source::Ordinary(r) => return r.linked::<R, T>(from, input, true, None),
                Source::Pair {
                    inputs,
                    reads,
                    right,
                    ..
                } => reads.pair_linked(*right, from.id(), find(&inputs.links)?)?,
                Source::Path { inputs, reads, .. } => {
                    reads.path_linked(from.id(), find(&inputs.links)?)?
                }
            };
            fetch::projected(value.as_ref())
        })
    }
    pub fn linked_through<
        R: WorthRelation,
        S: WorthRelation<To = R::To>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<S::From, T, I>,
    ) -> Result<Option<T>, Unproduced>
    where
        C: d::ReadsLinked<(R, S), I>,
    {
        let input = ProducerDecl::linked_through::<R, S, T, I>(field);
        self.ordinary(Op::link(&input), Some(from.id()), |r| {
            r.linked::<R, T>(from, input, S::RELATION.matches_endpoints::<S>(), None)
        })
    }
    pub fn linked_keyed<
        R: WorthRelation,
        E: d::ClassChild<Owner = R::To>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        from: EntityRef<R::From>,
        key: &[u8],
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Unproduced>
    where
        C: d::ReadsLinked<(R, E, ()), I>,
    {
        let input = ProducerDecl::linked_keyed::<R, E, T, I>(field);
        self.ordinary(Op::link(&input), Some(from.id()), |r| {
            r.linked::<R, T>(from, input, true, Some(key))
        })
    }
}
impl<C> EarlierReads<'_, C> {
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced>
    where
        C: d::ReadsEarlierField<E, I>,
    {
        self.0
            .column::<E, T, I>(id.id(), field, Op::Earlier(field.id()))
    }
}
