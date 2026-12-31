use super::{
    d, EarlierReads, EntityRef, Op, ProducerDefect, ProducerReads, ProducerStop, Source,
    WorthEntity, WorthRelation,
};
use crate::produce::{fetch, refusal::codec};
use d::lowering::{FieldRef, FieldType, JoinEnd, ProducerDecl};
use d::FormulaField;
use worth_id::EntityId;
use worth_value::Value;

/// The program declares every layout and field a capability names.
fn undeclared<E>(_: E) -> ProducerDefect {
    ProducerDefect::Undeclared
}

impl<C> ProducerReads<'_, C> {
    /// Read one placed field. The row kind fixes the handle even for a
    /// pair whose ends mix authored entities and witnessed rows.
    pub fn read_field<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        row: E::Ref,
        field: FieldRef<E, T, I>,
    ) -> Result<T, ProducerStop>
    where
        C: d::lowering::ReadsField<E, I>,
    {
        match row.to_value() {
            Ok(Value::Entity(id)) => self.column::<E, T, I>(id, field, Op::Field(field.id())),
            // A handle is an entity by construction.
            _ => self.call(Op::Field(field.id()), None, |_| {
                Err(ProducerDefect::Codec.into())
            }),
        }
    }
    fn column<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        id: EntityId,
        field: FieldRef<E, T, I>,
        op: Op,
    ) -> Result<T, ProducerStop> {
        self.call(op, Some(id), |source| {
            let layouts = match source {
                Source::Ordinary(r) => {
                    if r.inputs.declared.get(&id.table()) != Some(&E::END) {
                        return Err(source.refuse(ProducerDefect::Undeclared));
                    }
                    if T::CONTENT.labels && !r.inputs.labels.contains(&field.id()) {
                        return Err(source.refuse(ProducerDefect::Undeclared));
                    }
                    &r.inputs.layouts
                }
                Source::Pair { inputs, .. } => &inputs.layouts,
                Source::Path { inputs, .. } => &inputs.layouts,
            };
            let layout = fetch::layout(layouts, E::ROW_NAME).map_err(undeclared)?;
            if id.table() != layout.table() || !layout.holds_fields_of::<E>() {
                return Err(source.refuse(ProducerDefect::Undeclared));
            }
            let slot = layout.slot(field.index()).map_err(undeclared)?;
            let cell = match source {
                Source::Ordinary(r) => r.reads.borrow_mut().get(id, slot.aspect())?,
                Source::Pair {
                    reads,
                    right,
                    restricted,
                    ..
                } => reads.pair_field(*right, (id, slot.aspect()), *restricted)?,
                Source::Path { reads, .. } => reads.path_field(id, slot.aspect())?,
            };
            let value = slot
                .value(cell.as_deref().unwrap_or_default())
                .map_err(codec)?;
            if let (Source::Path { references, .. }, Some(Value::Entity(target))) =
                (source, value.as_ref())
            {
                references.insert(*target);
            }
            Ok(T::read_slot(value.as_ref(), field.name()).map_err(codec)?)
        })
    }
    /// The settled result, independently of permission to inspect its source.
    pub fn formula_value<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Option<T>, ProducerStop>
    where
        C: d::lowering::EvaluatesField<E, I>,
    {
        self.ordinary(Op::Evaluates(field.id()), Some(id.id()), |r| {
            let aspect = r
                .layout(id)?
                .evaluated_formula_slot(field.index())
                .map_err(|_| ProducerDefect::Undeclared)?
                .aspect();
            let cell = r.reads.borrow_mut().get(id.id(), aspect)?;
            fetch::projected(cell.as_deref().and_then(|v| v.first()))
        })
    }
    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, ProducerStop>
    where
        C: d::lowering::ReadsLinked<(R,), I>,
    {
        let input = ProducerDecl::linked_field::<R, T, I>(field);
        self.call(Op::link(&input), Some(from.id()), |s| {
            let find = |links: &[fetch::Link]| {
                links
                    .iter()
                    .find(|(d, _)| *d == input)
                    .map(|(_, l)| *l)
                    .ok_or(ProducerDefect::Undeclared)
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
    ) -> Result<Option<T>, ProducerStop>
    where
        C: d::lowering::ReadsLinked<(R, S), I>,
    {
        let input = ProducerDecl::linked_through::<R, S, T, I>(field);
        self.ordinary(Op::link(&input), Some(from.id()), |r| {
            r.linked::<R, T>(from, input, S::RELATION.matches_endpoints::<S>(), None)
        })
    }
    pub fn linked_keyed<
        R: WorthRelation,
        E: d::lowering::ClassChild<Owner = R::To>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        from: EntityRef<R::From>,
        key: &E::Key,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, ProducerStop>
    where
        E::Key: d::lowering::WorthKey,
        C: d::lowering::ReadsLinked<(R, E, ()), I>,
    {
        let input = ProducerDecl::linked_keyed::<R, E, T, I>(field);
        let encoded = match d::lowering::WorthKey::encode_key(key) {
            Ok(encoded) => encoded,
            Err(_) => {
                return self.call(Op::link(&input), Some(from.id()), |_| {
                    Err(ProducerDefect::Codec.into())
                });
            }
        };
        self.ordinary(Op::link(&input), Some(from.id()), |r| {
            r.linked::<R, T>(from, input, true, Some(encoded.as_bytes()))
        })
    }
}
impl<C> EarlierReads<'_, C> {
    pub fn read_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<T, ProducerStop>
    where
        C: d::lowering::ReadsEarlierField<E, I>,
    {
        self.0
            .column::<E, T, I>(id.id(), field, Op::Earlier(field.id()))
    }
}
