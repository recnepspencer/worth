//! Each root owns its complete set of witnessed path rows.
mod observation;
mod walk;
use super::{refusal, ProducerRegistry};
use crate::{
    schema::{aspect_id, EntityLayout, IndexPlan, LoweredIndex, Predicate, ProducedOutput},
    Error,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
    sync::Arc,
};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    EntityRef, FieldRef, FieldType, IndexDecl, IndexProbe, OpenOf, PathDecl, ProducerDecl,
    ProgramDecl, WorthEntity, WorthIndex, WorthPathProducer, WorthRelation, WorthSettledRow,
};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, IndexQuery, LinkedInput, Unproduced,
};
use worth_value::Value;

/// The current step, its decided parent, and the ordered route including this step.
// v2-guard: plain-data
pub struct PathStep<'a, W: WorthPathProducer> {
    pub root: EntityRef<W::Root>,
    pub step: EntityRef<W::Step>,
    pub parent: Option<&'a OpenOf<W::Row>>,
    pub trail: &'a [EntityRef<W::Step>],
}
/// A decided step and the continuation selected for this path.
// v2-guard: plain-data
pub struct Reached<W: WorthPathProducer> {
    pub row: OpenOf<W::Row>,
    pub below: Below<W::Container>,
}
/// Stop preserves the current row. Returning None from the callback suppresses it too.
pub enum Below<C: WorthEntity> {
    Declared,
    /// A reference obtained from a field read on this path. The new
    /// container witnesses all descendants reached through it.
    Substituted(EntityRef<C>),
    Stop,
}

type Layouts = BTreeMap<TableId, EntityLayout>;
type Indexes = BTreeMap<&'static str, LoweredIndex>;
pub(super) type Install =
    Box<dyn Fn(&ProgramDecl, &Layouts, &Indexes) -> Result<ProducedOutput, Error> + Send + Sync>;
type Decide<W> = dyn Fn(&mut PathReads<'_, W>, PathStep<'_, W>) -> Result<Option<Reached<W>>, Unproduced>
    + Send
    + Sync;
struct Inputs {
    meter: Arc<crate::schema::PathMeter>,
    path: PathDecl,
    layouts: Layouts,
    indexes: BTreeMap<&'static str, (IndexDecl, LoweredIndex)>,
    links: Vec<(worth_query_decl::LinkedInput, LinkedInput)>,
    members: SchemaAspectId,
    start: SchemaAspectId,
    output: EntityLayout,
}
impl ProducerRegistry {
    pub(crate) fn paths<W: WorthPathProducer>(
        &mut self,
        decide: impl Fn(&mut PathReads<'_, W>, PathStep<'_, W>) -> Result<Option<Reached<W>>, Unproduced>
            + Send
            + Sync
            + 'static,
    ) {
        let decide: Arc<Decide<W>> = Arc::new(decide);
        let install: Install = Box::new(move |program, layouts, indexes| {
            let inputs = Inputs::lower::<W>(program, layouts, indexes)?;
            let meter = Some(inputs.meter.clone());
            let links = inputs.links.clone();
            let table = W::Root::ENTITY.table();
            let aspect = aspect_id(W::NAME, "paths", 0);
            let binding = worth_relational::PathInputs {
                start: inputs.start,
                members: inputs.members,
                inward: inputs.path.inward.kind().get(),
                row_version: inputs.path.row.layout().version(),
                depth: inputs.path.max_depth,
                partition: inputs.path.row.partition(),
                fields: inputs
                    .path
                    .reads
                    .iter()
                    .map(|id| {
                        inputs
                            .layouts
                            .get(&TableId::derive(id.row()))
                            .ok_or(Error::Undeclared { name: id.row() })?
                            .aspect_of(id.index())
                    })
                    .collect::<Result<_, Error>>()?,
            };
            let run = decide.clone();
            let mut derived = DerivedDecl::tracked(aspect, move |reads, root| {
                walk::settle::<W>(reads, &inputs, root, &*run)?;
                Ok(DerivedOutput::Absent)
            })
            .emits(W::Row::SETTLED.layout().table())
            .with_version(W::PATHS.version)
            .paths(binding);
            for (_, link) in links {
                derived = derived.linked_input(link);
            }
            Ok(ProducedOutput {
                meter,
                producer: W::NAME,
                table,
                aspect: AspectDecl::field(aspect, table, worth_authz::FieldPolicy::Open),
                derived,
            })
        });
        if self.paths.insert(W::NAME, install).is_some() {
            self.twice.get_or_insert(W::NAME);
        }
    }
}

impl Inputs {
    fn lower<W: WorthPathProducer>(
        program: &ProgramDecl,
        layouts: &Layouts,
        indexes: &Indexes,
    ) -> Result<Self, Error> {
        let path = W::PATHS;
        let bad =
            || Error::unsupported(W::NAME, "path implementation differs from its declaration");
        if !program.parts().path_producers.contains(&path)
            || path.name() != W::NAME
            || path.row != W::Row::SETTLED
            || path.steps != W::Steps::INDEX
        {
            return Err(bad());
        }
        for entity in [W::Root::ENTITY, W::Step::ENTITY, W::Container::ENTITY] {
            if program.entity(entity.name()) != Some(&entity) {
                return Err(bad());
            }
        }
        let field = |id: worth_query_decl::FieldId| {
            layouts
                .get(&TableId::derive(id.row()))
                .ok_or_else(bad)?
                .aspect_of(id.index())
        };
        let start = field(path.root)?;
        let IndexPlan::Ordered {
            aspect: members, ..
        } = indexes.get(path.steps.name()).ok_or_else(bad)?.plan
        else {
            return Err(bad());
        };
        let mut links = Vec::new();
        for input in path.linked {
            links.push((
                *input,
                LinkedInput {
                    relation: input.relation().kind().get(),
                    back: None,
                    field: field(input.field())?,
                },
            ));
        }
        let output = layouts
            .get(&path.row.layout().table())
            .ok_or_else(bad)?
            .clone();
        let indexes = program
            .indexes()
            .iter()
            .filter_map(|d| Some((d.name(), (*d, *indexes.get(d.name())?))))
            .collect();
        Ok(Self {
            meter: Arc::default(),
            path,
            layouts: layouts.clone(),
            indexes,
            links,
            members,
            start,
            output,
        })
    }
}

#[derive(Clone)]
enum Request {
    Field(EntityId, SchemaAspectId),
    Linked(EntityId, LinkedInput),
    Class(EntityId, SchemaAspectId, IndexQuery),
    Denied,
}
type Fetch<'a> = dyn FnMut(Request) -> Result<Vec<Value>, Unproduced> + 'a;
/// The callback can inspect its witnesses, their disclosure classes and
/// the public projections explicitly released along declared links.
pub struct PathReads<'a, W: WorthPathProducer> {
    inputs: &'a Inputs,
    visible: BTreeSet<EntityId>,
    references: BTreeSet<EntityId>,
    fetch: &'a mut Fetch<'a>,
    producer: PhantomData<fn() -> W>,
}
impl<W: WorthPathProducer> PathReads<'_, W> {
    fn denied<T>(&mut self) -> Result<T, Unproduced> {
        (self.fetch)(Request::Denied)?;
        Err(Unproduced::refused("undeclared path read"))
    }
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        witness: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        let Some(layout) = self.inputs.layouts.get(&E::ENTITY.table()) else {
            return self.denied();
        };
        if !self.visible.contains(&witness.id())
            || !self.inputs.path.reads.contains(&field.id())
            || layout.admit_row_type::<E>().is_err()
        {
            return self.denied();
        }
        let Some(slot) = layout.slots.get(field.index()) else {
            return self.denied();
        };
        let cell = (self.fetch)(Request::Field(witness.id(), slot.aspect))?;
        let value = slot.value(&cell).map_err(refusal)?;
        if let Some(Value::Entity(id)) = &value {
            self.references.insert(*id);
        }
        T::read_slot(value.as_ref(), field.name()).map_err(refusal)
    }
    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        let input = ProducerDecl::linked_field::<R, T, I>(field);
        let Some((_, link)) = self.inputs.links.iter().find(|(d, _)| *d == input) else {
            return self.denied();
        };
        if !self.visible.contains(&from.id()) {
            return self.denied();
        }
        let values = (self.fetch)(Request::Linked(from.id(), *link))?;
        values
            .first()
            .map(T::from_value)
            .transpose()
            .map_err(refusal)
    }
    pub fn class_rows<I: WorthIndex<On: WorthEntity>, C: WorthEntity>(
        &mut self,
        witness: EntityRef<C>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let Some((decl, index)) = self.inputs.indexes.get(I::INDEX.name()) else {
            return self.denied();
        };
        if *decl != I::INDEX
            || !self.visible.contains(&witness.id())
            || index.table != I::On::ENTITY.table()
        {
            return self.denied();
        }
        let (aspect, query) = match (index.plan, probe) {
            (IndexPlan::Ordered { aspect, .. }, IndexProbe::Exact(v)) => (aspect, exact(v)?),
            _ => {
                let p = Predicate::new(decl.name(), index.plan, probe).map_err(refusal)?;
                (p.aspect, p.query)
            }
        };
        let mut found = Vec::new();
        for value in (self.fetch)(Request::Class(witness.id(), aspect, query))? {
            if let Value::Entity(id) = value {
                self.visible.insert(id);
                found.push(EntityRef::new(id).map_err(refusal)?);
            }
        }
        Ok(found)
    }
}

fn fetch(reads: &mut DerivedReads<'_, '_>, request: Request) -> Result<Vec<Value>, Unproduced> {
    let value = match request {
        Request::Field(id, aspect) => {
            return Ok(reads
                .path_field(id, aspect)?
                .as_deref()
                .unwrap_or_default()
                .to_vec())
        }
        Request::Linked(id, link) => reads.path_linked(id, link)?,
        Request::Class(id, aspect, query) => {
            return Ok(reads
                .path_members(Some(id), aspect, query)?
                .into_iter()
                .map(Value::Entity)
                .collect())
        }
        Request::Denied => return Err(reads.undisclosed_link()),
    };
    Ok(value.into_iter().collect())
}

fn exact(value: &Value) -> Result<IndexQuery, Unproduced> {
    let key = value
        .ordered_key()
        .ok_or_else(|| Unproduced::refused("invalid ordered membership key"))?;
    Ok(IndexQuery::Neighbor {
        end: Some(key.clone()),
        key,
        predecessor: false,
        inclusive: true,
    })
}
