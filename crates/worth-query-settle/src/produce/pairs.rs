//! Each left row owns dynamic keyed child nodes for the pairs it is the left
//! end of: one `Decide(right)` node per matched partner and, when the row
//! declares a restricted detail payload, a `Detail(right)` sub-child node.
mod join;

use std::collections::BTreeSet;

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::lowering::{FieldType, WorthIndex, WorthPairProducer, WorthSettledRow};
use worth_query_decl::{
    lowering::DetailOf, lowering::DetailRefusalOf, lowering::EndRef, lowering::FieldId,
    lowering::IndexDecl, lowering::JoinEnd, lowering::OpenOf, lowering::PairDecl,
    lowering::WitnessedProducer, ProgramDecl,
};
use worth_relational::{DerivedDecl, DerivedOutput, PairEnd, PairInputs, ProducerStop};
use worth_value::Value;

use super::settled::output;
use super::{
    dispatch::{self, Manifest},
    fetch, ProducerReads, Unproduced,
};
use super::{refusal::codec, Layouts, LoweredIndexes, SettlementBindings};
use crate::schema::{aspect_id, EntityLayout, WorkMeter};
use crate::Error;

type Decide<W> = dyn Fn(
        &mut ProducerReads<'_, W>,
        EndRef<<W as WorthPairProducer>::Left>,
        EndRef<<W as WorthPairProducer>::Right>,
    ) -> Result<
        Option<OpenOf<<W as WorthPairProducer>::Row>>,
        Unproduced<<W as WitnessedProducer>::Refusal>,
    > + Send
    + Sync;
type Detail<W> = dyn Fn(
        &mut ProducerReads<'_, <W as WorthPairProducer>::Detail>,
        EndRef<<W as WorthPairProducer>::Left>,
        EndRef<<W as WorthPairProducer>::Right>,
        &OpenOf<<W as WorthPairProducer>::Row>,
    ) -> Result<
        DetailOf<<W as WorthPairProducer>::Row>,
        Unproduced<DetailRefusalOf<<W as WorthPairProducer>::Row>>,
    > + Send
    + Sync;

/// One producer's two callbacks.
struct Callbacks<W: WorthPairProducer> {
    decide: Box<Decide<W>>,
    detail: Box<Detail<W>>,
}

/// A joined index as the engine reads one of its rows.
struct Joined {
    row: EntityLayout,
    plan: crate::schema::LoweredIndex,
    /// The row's own undecided status, where a producer settles it.
    status: Option<SchemaAspectId>,
}

pub(super) struct Inputs {
    pub(super) settlement: Arc<crate::SettlementConfinement>,
    open: Manifest,
    detail: Manifest,
    meter: Arc<WorkMeter>,
    pair: PairDecl,
    pub(super) layouts: Layouts,
    pub(super) links: Vec<fetch::Link>,
    left: Joined,
    right: Joined,
    output: EntityLayout,
}

impl SettlementBindings {
    pub fn pairs_without_detail<
        W: WorthPairProducer<Row: WorthSettledRow<Detail = worth_query_decl::lowering::NoDetail>>,
    >(
        &mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) {
        // A pair without detail must never spawn a detail node.
        self.pairs::<W>(decide, |_, _, _, _| {
            Err(
                super::ProducerStop::defect(worth_relational::ProducerDefect::InvalidEmission)
                    .into(),
            )
        });
    }

    pub fn pairs<W: WorthPairProducer>(
        &mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: impl Fn(
                &mut ProducerReads<'_, W::Detail>,
                EndRef<W::Left>,
                EndRef<W::Right>,
                &OpenOf<W::Row>,
            ) -> Result<DetailOf<W::Row>, Unproduced<DetailRefusalOf<W::Row>>>
            + Send
            + Sync
            + 'static,
    ) {
        let callbacks = Arc::new(Callbacks::<W> {
            decide: Box::new(decide),
            detail: Box::new(detail),
        });
        let settlement = self.settlement.clone();
        let install = Box::new(
            move |program: &ProgramDecl, layouts: &Layouts, indexes: &LoweredIndexes| {
                let inputs = Arc::new(Inputs::lower::<W>(
                    program,
                    layouts,
                    indexes,
                    settlement.clone(),
                )?);
                let table = inputs.left.row.table();
                let aspect = aspect_id(W::NAME, "pairs", 0);
                let (meter, links) = (inputs.meter.clone(), inputs.links.clone());
                let binding = inputs.binding()?;
                let (parent_in, child_in) = (inputs.clone(), inputs);
                let run = callbacks.clone();
                let (cut_meter, ret_meter) = (meter.clone(), meter.clone());
                let derived = DerivedDecl::tracked(aspect, move |reads, left| {
                    join::spawn_partners(reads, &parent_in, left)?;
                    Ok(DerivedOutput::Absent)
                })
                .with_children(move |reads, left, key, payload| {
                    join::settle_child::<W>(reads, &child_in, left, key, payload, &run)?;
                    Ok(DerivedOutput::Absent)
                })
                .on_child_settled(move |key, equal, repeated| {
                    let decided = key.first() == Some(&join::TAG_DECIDE);
                    cut_meter.settled(equal && decided, repeated);
                })
                .on_retract(move |count| ret_meter.add_retracted(count))
                .emits(W::Row::SETTLED.layout().table())
                .pairs(binding);
                Ok(output(W::NAME, table, meter, links, derived))
            },
        );
        self.install_settled(W::NAME, install);
    }
}

impl Inputs {
    fn lower<W: WorthPairProducer>(
        program: &ProgramDecl,
        layouts: &Layouts,
        indexes: &LoweredIndexes,
        settlement: Arc<crate::SettlementConfinement>,
    ) -> Result<Self, Error> {
        let pair = W::PAIRS;
        if !program.parts().pair_producers.contains(&pair)
            || pair.name() != W::NAME
            || pair.row != W::Row::SETTLED
            || (pair.left, pair.right) != (W::LeftIndex::INDEX, W::RightIndex::INDEX)
        {
            return Err(Error::unsupported(
                W::NAME,
                "pair implementation differs from its declaration",
            ));
        }
        let paths = (program.parts().path_producers.iter()).map(|p| (p.row.name(), p.name()));
        let pairs = (program.parts().pair_producers.iter()).map(|p| (p.row.name(), p.name()));
        let producers: Vec<_> = paths.chain(pairs).collect();
        let joined = |index: &IndexDecl| {
            let producer = producers.iter().find(|(row, _)| *row == index.on());
            let lowered = indexes.get(index.name());
            Ok::<_, Error>(Joined {
                row: fetch::layout(layouts, index.on())?.clone(),
                plan: *lowered.ok_or(Error::Undeclared { name: index.name() })?,
                status: producer.map(|(_, producer)| crate::schema::status_id(producer)),
            })
        };
        Ok(Self {
            settlement,
            open: Manifest::witness(pair.reads, pair.linked, &[]),
            detail: Manifest::witness(pair.detail_reads, &[], &[]),
            meter: Arc::default(),
            links: fetch::links(layouts, pair.linked)?,
            left: joined(&pair.left)?,
            right: joined(&pair.right)?,
            output: fetch::layout(layouts, pair.row.name())?.clone(),
            layouts: layouts.clone(),
            pair,
        })
    }

    fn binding(&self) -> Result<PairInputs, Error> {
        let aspects = |fields: &[FieldId]| {
            let fields = fields.iter().map(|&id| fetch::aspect_of(&self.layouts, id));
            fields.collect::<Result<BTreeSet<_>, _>>()
        };
        let fields = aspects(self.pair.reads)?;
        let detail = self.pair.row.detail().map(usize::from);
        // An open field the detail set repeats is already an open input.
        let mut restricted = aspects(self.pair.detail_reads)?;
        restricted.retain(|field| !fields.contains(field));
        let [left, right] = self.sides();
        Ok(PairInputs {
            version: self.pair.version,
            row_version: self.pair.row.layout().version(),
            pad: self.pair.pad.map(f64::to_bits),
            ends: [self.left.end()?, self.right.end()?],
            sides: [self.output.aspect_of(left)?, self.output.aspect_of(right)?],
            fields,
            detail: restricted,
            payload: detail.map(|at| self.output.aspect_of(at)).transpose()?,
        })
    }

    fn sides(&self) -> [usize; 2] {
        use worth_query_decl::lowering::SettledKey::{Pair, Path};
        match self.pair.row.key() {
            Pair { left, right } => [left.into(), right.into()],
            // Assembly gave a pair producer a pair's row.
            Path { root, .. } => [root.into(); 2],
        }
    }
}

impl Joined {
    fn end(&self) -> Result<PairEnd, Error> {
        let (area, keys) = self.plan.join_fields();
        let keys = area.into_iter().chain(keys);
        let Some(aspect) = self.plan.join_aspect() else {
            return Err(Error::unsupported(
                self.row.name(),
                "a pair joins spatial or ordered indexes",
            ));
        };
        Ok(PairEnd {
            table: self.row.table(),
            index: aspect,
            keys: keys
                .map(|at| self.row.aspect_of(at))
                .collect::<Result<_, _>>()?,
            status: self.status,
        })
    }
}

fn end_ref<E: JoinEnd>(id: EntityId) -> Result<E::Ref, ProducerStop> {
    Ok(E::Ref::from_value(&Value::Entity(id)).map_err(codec)?)
}
