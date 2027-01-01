//! Each root owns dynamic keyed child nodes for its witnessed path steps.
mod walk;
use super::settled::output;
use super::{
    dispatch::{self, Manifest},
    fetch::{self, exact},
    ProducerReads, Unproduced,
};
use super::{refusal::codec, Install, Layouts, LoweredIndexes, SettlementBindings};
use crate::{
    schema::{aspect_id, EntityLayout, LoweredIndex},
    Error,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::lowering::{WorthEntity, WorthIndex, WorthPathProducer, WorthSettledRow};
use worth_query_decl::{
    lowering::IndexDecl, lowering::OpenOf, lowering::PathDecl, lowering::SettledKey,
    lowering::WitnessedProducer, EntityRef, ProgramDecl,
};
use worth_relational::{DerivedDecl, DerivedOutput, DerivedReads, ProducerDefect, ProducerStop};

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

type Decide<W> = dyn Fn(
        &mut ProducerReads<'_, W>,
        PathStep<'_, W>,
    ) -> Result<Option<Reached<W>>, Unproduced<<W as WitnessedProducer>::Refusal>>
    + Send
    + Sync;
pub(super) struct Inputs {
    pub(super) settlement: Arc<crate::SettlementConfinement>,
    manifest: Manifest,
    meter: Arc<crate::schema::WorkMeter>,
    pub(super) path: PathDecl,
    pub(super) layouts: Layouts,
    pub(super) indexes: BTreeMap<&'static str, (IndexDecl, LoweredIndex)>,
    pub(super) links: Vec<fetch::Link>,
    members: SchemaAspectId,
    start: SchemaAspectId,
    partition: u16,
    terminal: Option<u16>,
    output: EntityLayout,
}
impl SettlementBindings {
    pub fn paths<W: WorthPathProducer>(
        &mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                PathStep<'_, W>,
            ) -> Result<Option<Reached<W>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) {
        let decide: Arc<Decide<W>> = Arc::new(decide);
        let settlement = self.settlement.clone();
        let install: Install = Box::new(move |program, layouts, indexes| {
            let inputs = Arc::new(Inputs::lower::<W>(
                program,
                layouts,
                indexes,
                settlement.clone(),
            )?);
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
                terminal: inputs.terminal,
                fields: inputs
                    .path
                    .reads
                    .iter()
                    .map(|&id| fetch::aspect_of(layouts, id))
                    .collect::<Result<_, Error>>()?,
            };
            let (root_in, child_in) = (inputs.clone(), inputs);
            let run = decide.clone();
            let (cut_meter, ret_meter) = (meter.clone(), meter.clone());
            let derived = DerivedDecl::tracked(aspect, move |reads, root| {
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
            Ok(output(W::NAME, table, meter, links, derived))
        });
        self.install_settled(W::NAME, install);
    }
}

impl Inputs {
    fn lower<W: WorthPathProducer>(
        program: &ProgramDecl,
        layouts: &Layouts,
        indexes: &LoweredIndexes,
        settlement: Arc<crate::SettlementConfinement>,
    ) -> Result<Self, Error> {
        let path = W::PATHS;
        let SettledKey::Path {
            root: partition,
            terminal,
        } = path.row.key()
        else {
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
        let start = fetch::aspect_of(layouts, path.root)?;
        let Some(members) = indexes.get(path.steps.name()).ok_or_else(bad)?.ordered() else {
            return Err(bad());
        };
        let links = fetch::links(layouts, path.linked)?;
        let output = fetch::layout(layouts, path.row.name())?.clone();
        let indexes = path
            .probes
            .iter()
            .filter_map(|d| Some((d.name(), (*d, *indexes.get(d.name())?))))
            .collect();
        Ok(Self {
            settlement,
            manifest: Manifest::witness(path.reads, path.linked, path.probes),
            meter: Arc::default(),
            path,
            layouts: layouts.clone(),
            indexes,
            links,
            members,
            start,
            partition,
            terminal,
            output,
        })
    }
}

impl Inputs {
    pub(super) fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        visible: &mut BTreeSet<EntityId>,
        witness: EntityId,
        probe: &worth_query_decl::lowering::RawIndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop> {
        let Some((decl, index)) = self.indexes.get(I::INDEX.name()) else {
            return Err(reads.undisclosed_link());
        };
        if *decl != I::INDEX
            || !visible.contains(&witness)
            || index.table() != I::On::ENTITY.table()
        {
            return Err(reads.undisclosed_link());
        }
        let layout = self
            .layouts
            .get(&index.table())
            .ok_or_else(|| reads.undisclosed_link())?;
        if !decl.labels_declared(layout.fields(), self.path.labels) {
            return Err(ProducerDefect::Undeclared.into());
        }
        let (aspect, query) = match (index.ordered(), probe) {
            (Some(aspect), worth_query_decl::lowering::RawIndexProbe::Exact(v)) => {
                (aspect, exact(v)?)
            }
            _ => {
                let p = index.predicate(decl.name(), probe).map_err(codec)?;
                (p.aspect(), p.into_query())
            }
        };
        reads
            .path_members(Some(witness), aspect, query)?
            .into_iter()
            .map(|id| {
                visible.insert(id);
                Ok(EntityRef::new(id).map_err(codec)?)
            })
            .collect()
    }
}
