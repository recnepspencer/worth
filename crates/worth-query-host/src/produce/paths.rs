//! Each root owns dynamic keyed child nodes for its witnessed path steps.
mod walk;
use super::fetch::{self, exact, DirectRead, ReadOp};
use super::{refusal, Install, Layouts, LoweredIndexes, ProducerRegistry};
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
    ProgramDecl, SettledKey, WorthEntity, WorthIndex, WorthPathProducer, WorthRelation,
    WorthSettledRow,
};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, LinkedInput, Unproduced,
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

type Decide<W> = dyn Fn(&mut PathReads<'_, W>, PathStep<'_, W>) -> Result<Option<Reached<W>>, Unproduced>
    + Send
    + Sync;
struct Inputs {
    meter: Arc<crate::schema::WorkMeter>,
    path: PathDecl,
    layouts: Layouts,
    indexes: BTreeMap<&'static str, (IndexDecl, LoweredIndex)>,
    links: Vec<(worth_query_decl::LinkedInput, LinkedInput)>,
    members: SchemaAspectId,
    start: SchemaAspectId,
    partition: u16,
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
            let inputs = Arc::new(Inputs::lower::<W>(program, layouts, indexes)?);
            let meter = inputs.meter.clone();
            let links = inputs.links.clone();
            let table = W::Root::ENTITY.table();
            let aspect = aspect_id(W::NAME, "paths", 0);
            let binding = worth_relational::PathInputs {
                start: inputs.start,
                members: inputs.members,
                inward: inputs.path.inward.kind().get(),
                row_version: inputs.path.row.layout().version(),
                depth: inputs.path.max_depth,
                partition: inputs.partition,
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
            let (root_in, child_in) = (inputs.clone(), inputs);
            let run = decide.clone();
            let (cut_meter, ret_meter) = (meter.clone(), meter.clone());
            let mut derived = DerivedDecl::tracked(aspect, move |reads, root| {
                walk::spawn_root(reads, &root_in, root)?;
                Ok(DerivedOutput::Absent)
            })
            .with_children(move |reads, root, _key, payload| {
                walk::settle_step::<W>(reads, &child_in, root, payload, &*run)?;
                Ok(DerivedOutput::Absent)
            })
            .on_child_settled(move |_, equal, repeated| cut_meter.settled(equal, repeated))
            .on_retract(move |count| ret_meter.add_retracted(count))
            .emits(W::Row::SETTLED.layout().table())
            .with_version(W::PATHS.version)
            .paths(binding);
            for (_, link) in links {
                derived = derived.linked_input(link);
            }
            Ok(ProducedOutput {
                meter: Some(meter),
                producer: W::NAME,
                table,
                aspect: AspectDecl::field(aspect, table, worth_authz::FieldPolicy::Open),
                derived,
            })
        });
        if self.settled.insert(W::NAME, install).is_some() {
            self.twice.get_or_insert(W::NAME);
        }
    }
}

impl Inputs {
    fn lower<W: WorthPathProducer>(
        program: &ProgramDecl,
        layouts: &Layouts,
        indexes: &LoweredIndexes,
    ) -> Result<Self, Error> {
        let path = W::PATHS;
        let SettledKey::Path { root: partition } = path.row.key() else {
            return Err(Error::unsupported(
                W::NAME,
                "a path row is keyed by its root",
            ));
        };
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
            partition,
            output,
        })
    }
}

/// The callback can inspect its witnesses, their disclosure classes and
/// the public projections explicitly released along declared links.
pub struct PathReads<'a, W: WorthPathProducer> {
    inputs: &'a Inputs,
    visible: BTreeSet<EntityId>,
    references: BTreeSet<EntityId>,
    read: &'a mut DirectRead<'a>,
    producer: PhantomData<fn() -> W>,
}
impl<W: WorthPathProducer> PathReads<'_, W> {
    fn denied<T>(&mut self) -> Result<T, Unproduced> {
        fetch::denied(self.read)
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
        let (read, value) = fetch::field(self.read, layout, witness.id(), field)?;
        if let Some(Value::Entity(id)) = value {
            self.references.insert(id);
        }
        Ok(read)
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
        fetch::linked(self.read, from.id(), *link)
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
        for value in (self.read)(ReadOp::Class(witness.id(), aspect, query))? {
            if let Value::Entity(id) = value {
                self.visible.insert(id);
                found.push(EntityRef::new(id).map_err(refusal)?);
            }
        }
        Ok(found)
    }
}

fn direct_path(reads: &mut DerivedReads<'_, '_>, op: ReadOp) -> Result<Vec<Value>, Unproduced> {
    Ok(match op {
        ReadOp::Field(id, aspect) => fetch::values(reads.path_field(id, aspect)?),
        ReadOp::Linked(id, link) => reads.path_linked(id, link)?.into_iter().collect(),
        ReadOp::Class(id, aspect, query) => reads
            .path_members(Some(id), aspect, query)?
            .into_iter()
            .map(Value::Entity)
            .collect(),
        ReadOp::Denied => return Err(reads.undisclosed_link()),
    })
}
