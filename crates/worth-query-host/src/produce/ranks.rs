//! Lower one authored rank index and optional footprint per subject table.
use super::{
    BTreeMap, DerivedDecl, EntityLayout, Error, Order, ProducedOutput, ProducerRegistry,
    ProgramDecl, TableId,
};
use crate::schema::ClassSide;
use std::any::TypeId;
use std::sync::Arc;
use worth_query_decl::{
    decode_atomic, FieldRef, FieldType, RankedFootprint, SettledProducer, WorthEntity,
    WorthProducer,
};

pub(super) type Binding =
    Box<dyn Fn(&EntityLayout, DerivedDecl) -> Result<DerivedDecl, Error> + Send + Sync>;

/// A stage footprint, bound only to the very producer types it was
/// registered for.
pub(super) struct Projection {
    consumer: TypeId,
    source: TypeId,
    bind: Box<dyn Fn(DerivedDecl) -> DerivedDecl + Send + Sync>,
}

impl ProducerRegistry {
    pub(crate) fn stage_footprint<W: SettledProducer<Footprint: WorthProducer>>(
        &mut self,
        version: u64,
        extract: impl Fn(<W::Footprint as WorthProducer>::Output) -> RankedFootprint
            + Send
            + Sync
            + 'static,
    ) {
        if self.stages.contains_key(W::NAME) {
            self.twice.get_or_insert(W::NAME);
            return;
        }
        let extract = Arc::new(extract);
        let source = super::aspect_id(W::Footprint::NAME, "produced", 0);
        self.stages.insert(
            W::NAME,
            Projection {
                consumer: TypeId::of::<W>(),
                source: TypeId::of::<W::Footprint>(),
                bind: Box::new(move |d| {
                    let extract = extract.clone();
                    d.footprint_versioned(source, version, move |cell| {
                        let [value] = cell else {
                            return Err(worth_relational::Error::Schema(
                                "missing stage footprint input",
                            ));
                        };
                        let value = decode_atomic(value).map_err(|_| {
                            worth_relational::Error::Schema(
                                "a stage footprint requires an inline producer output",
                            )
                        })?;
                        Ok(extract(value))
                    })
                }),
            },
        );
    }

    pub(super) fn bind_projection(
        &self,
        registration: &super::Registration,
        output: &mut ProducedOutput,
    ) -> Result<(), Error> {
        let decl = &registration.decl;
        let name = decl.name();
        match (decl.footprint_source(), self.stages.get(name)) {
            (None, None) => Ok(()),
            (Some(_), None) => Err(Error::Schema {
                producer: name,
                root: decl
                    .rank()
                    .map_or(registration.subject.name(), |(rank, _)| rank.row()),
            }),
            (Some(source), Some(p))
                if p.consumer == registration.producer
                    && self.registered.get(source).is_some_and(|r| {
                        r.producer == p.source
                            && decl
                                .rank()
                                .is_some_and(|(rank, _)| r.subject.name() == rank.row())
                    }) =>
            {
                output.derived = (p.bind)(output.derived.clone());
                Ok(())
            }
            _ => Err(Error::unsupported(
                name,
                "register stage_footprint with the declared producer on this root",
            )),
        }
    }

    pub(crate) fn footprint<
        E: WorthEntity,
        T: FieldType + 'static,
        const I: u16,
        F: Into<RankedFootprint>,
    >(
        &mut self,
        field: FieldRef<E, T, I>,
        version: u64,
        extract: impl Fn(T) -> F + Send + Sync + 'static,
    ) {
        if self.footprints.contains_key(&E::ENTITY.table()) {
            self.twice.get_or_insert(E::ROW_NAME);
            return;
        }
        let extract = Arc::new(extract);
        let bind: Binding = Box::new(move |layout, index| {
            let name = field.name();
            let slot = *layout
                .slots
                .get(field.index())
                .ok_or(Error::Undeclared { name })?;
            let source = layout
                .fields
                .get(field.index())
                .ok_or(Error::Undeclared { name })?;
            if source.is_derived()
                || source.formula().is_some()
                || source.shape().policy() != worth_authz::FieldPolicy::Open
            {
                return Err(Error::unsupported(
                    name,
                    "footprints require an open stored field",
                ));
            }
            let extract = extract.clone();
            Ok(
                index.footprint_versioned(slot.aspect, version, move |cell| {
                    let invalid = |_| worth_relational::Error::Schema("invalid footprint field");
                    let value = slot.value(cell).map_err(invalid)?;
                    let value = T::read_slot(value.as_ref(), name)
                        .map_err(|_| worth_relational::Error::Schema("invalid footprint value"))?;
                    Ok(extract(value).into())
                }),
            )
        });
        self.footprints.insert(E::ENTITY.table(), bind);
    }
    pub(super) fn orders(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
    ) -> Result<BTreeMap<TableId, Order>, Error> {
        for &name in self.stages.keys() {
            if !self.registered.contains_key(name) {
                return Err(Error::ProducerUnregistered { producer: name });
            }
        }
        let mut orders = BTreeMap::new();
        for registration in self.registered.values() {
            let Some((rank, owner)) = registration.decl.rank() else {
                continue;
            };
            let subject = rank.row();
            let table = program
                .entity(subject)
                .ok_or(Error::Undeclared { name: subject })?
                .table();
            let name = registration.decl.name();
            let layout = layouts
                .get(&table)
                .ok_or(Error::unsupported(name, "unknown rank subject"))?;
            let Some(source) = layout.fields.get(rank.index()) else {
                return Err(Error::unsupported(name, "unknown rank field"));
            };
            let Some(ClassSide::Child { via, .. }) = layout.class else {
                return Err(Error::unsupported(name, "rank requires a disclosure owner"));
            };
            if (owner.row() == subject && via != owner.index())
                || source.is_derived()
                || source.formula().is_some()
                || source.identity() != <u64 as worth_query_decl::FieldType>::IDENTITY
            {
                return Err(Error::unsupported(
                    name,
                    "rank requires an authored u64 and the subject's disclosure owner",
                ));
            }
            let field = layout.aspect_of(rank.index())?;
            let owner = layout.aspect_of(via)?;
            let order = orders.entry(table).or_insert_with(|| {
                let (aspect, derived) =
                    DerivedDecl::rank_index(table, field, source.shape().policy());
                // Program names are unique across entities and producers.
                let index = ProducedOutput {
                    meter: None,
                    producer: subject,
                    table,
                    aspect,
                    derived,
                };
                Order {
                    field,
                    owner,
                    index,
                }
            });
            if order.field != field {
                return Err(Error::unsupported(
                    name,
                    "all stages of one subject use the same rank field",
                ));
            }
        }
        for (table, bind) in &self.footprints {
            let order = orders
                .get_mut(table)
                .ok_or(Error::unsupported("footprint", "missing rank declaration"))?;
            let layout = layouts.get(table).ok_or(Error::Undeclared {
                name: order.index.producer,
            })?;
            order.index.derived = bind(layout, order.index.derived.clone())?;
        }
        Ok(orders)
    }
}

impl Order {
    pub(super) fn owner_for(
        &self,
        registration: &super::Registration,
        layouts: &BTreeMap<TableId, EntityLayout>,
        rank: worth_query_decl::FieldId,
        via: worth_query_decl::FieldId,
    ) -> Result<worth_id::SchemaAspectId, Error> {
        if via.row() == rank.row() {
            return Ok(self.owner);
        }
        let child = layouts
            .get(&registration.subject.table())
            .ok_or(Error::Undeclared { name: via.row() })?;
        if via.row() != registration.subject.name()
            || !child.fields.get(via.index()).is_some_and(|f| {
                f.shape().target() == Some(rank.row())
                    && !f.shape().is_optional()
                    && f.members().is_none()
                    && !f.is_derived()
                    && f.formula().is_none()
            })
        {
            return Err(Error::unsupported(
                registration.decl.name(),
                "rank owner must reference the ranked parent",
            ));
        }
        child.aspect_of(via.index())
    }
}
