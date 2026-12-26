//! Each left row owns dynamic keyed child nodes for the pairs it is the left
//! end of: one `Decide(right)` node per matched partner and, when the row
//! declares a restricted detail payload, a `Detail(right)` sub-child node.
mod join;

use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    DetailOf, DetailPayload, EndRef, EntityRef, FieldId, FieldRef, FieldType, IndexDecl, JoinEnd,
    OpenOf, PairDecl, ProducerDecl, ProgramDecl, WorthIndex, WorthPairProducer, WorthRelation,
    WorthSettledRow,
};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, LinkedInput, PairEnd, PairInputs, Unproduced,
};
use worth_value::Value;

use super::fetch::{self, DirectRead, ReadOp};
use super::{refusal, Layouts, LoweredIndexes, ProducerRegistry};
use crate::schema::{aspect_id, EntityLayout, IndexPlan, ProducedOutput, WorkMeter};
use crate::Error;

type Decide<W> = dyn Fn(
        &mut PairReads<'_, W>,
        EndRef<<W as WorthPairProducer>::Left>,
        EndRef<<W as WorthPairProducer>::Right>,
    ) -> Result<Option<OpenOf<<W as WorthPairProducer>::Row>>, Unproduced>
    + Send
    + Sync;
type Detail<W> = dyn Fn(
        &mut DetailReads<'_, W>,
        &OpenOf<<W as WorthPairProducer>::Row>,
    ) -> Result<DetailOf<<W as WorthPairProducer>::Row>, Unproduced>
    + Send
    + Sync;

/// One producer's two callbacks.
struct Callbacks<W: WorthPairProducer> {
    decide: Box<Decide<W>>,
    detail: Box<Detail<W>>,
}

/// A joined index as the engine reads one of its rows.
struct Joined {
    row: EntityLayout,
    plan: IndexPlan,
    /// The row's own undecided status, where a producer settles it.
    status: Option<SchemaAspectId>,
}

struct Inputs {
    meter: Arc<WorkMeter>,
    pair: PairDecl,
    layouts: Layouts,
    links: Vec<(worth_query_decl::LinkedInput, LinkedInput)>,
    left: Joined,
    right: Joined,
    output: EntityLayout,
}

impl ProducerRegistry {
    pub(crate) fn pairs<W: WorthPairProducer>(
        &mut self,
        decide: impl Fn(
                &mut PairReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced>
            + Send
            + Sync
            + 'static,
        detail: impl Fn(&mut DetailReads<'_, W>, &OpenOf<W::Row>) -> Result<DetailOf<W::Row>, Unproduced>
            + Send
            + Sync
            + 'static,
    ) {
        let callbacks = Arc::new(Callbacks::<W> {
            decide: Box::new(decide),
            detail: Box::new(detail),
        });
        let install = Box::new(
            move |program: &ProgramDecl, layouts: &Layouts, indexes: &LoweredIndexes| {
                let inputs = Arc::new(Inputs::lower::<W>(program, layouts, indexes)?);
                let table = inputs.left.row.table;
                let aspect = aspect_id(W::NAME, "pairs", 0);
                let (meter, links) = (inputs.meter.clone(), inputs.links.clone());
                let binding = inputs.binding()?;
                let (parent_in, child_in) = (inputs.clone(), inputs);
                let run = callbacks.clone();
                let (cut_meter, ret_meter) = (meter.clone(), meter.clone());
                let mut derived = DerivedDecl::tracked(aspect, move |reads, left| {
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
            },
        );
        if self.settled.insert(W::NAME, install).is_some() {
            self.twice.get_or_insert(W::NAME);
        }
    }
}

impl Inputs {
    fn lower<W: WorthPairProducer>(
        program: &ProgramDecl,
        layouts: &Layouts,
        indexes: &LoweredIndexes,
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
                row: layout(layouts, index.on())?.clone(),
                plan: lowered
                    .ok_or(Error::Undeclared { name: index.name() })?
                    .plan,
                status: producer.map(|(_, producer)| aspect_id(producer, "status", 0)),
            })
        };
        let links = pair.linked.iter().map(|input| {
            let field = aspect_of(layouts, input.field())?;
            let relation = input.relation().kind().get();
            Ok((
                *input,
                LinkedInput {
                    relation,
                    back: None,
                    field,
                },
            ))
        });
        Ok(Self {
            meter: Arc::default(),
            links: links.collect::<Result<_, Error>>()?,
            left: joined(&pair.left)?,
            right: joined(&pair.right)?,
            output: layout(layouts, pair.row.name())?.clone(),
            layouts: layouts.clone(),
            pair,
        })
    }

    fn binding(&self) -> Result<PairInputs, Error> {
        let aspects = |fields: &[FieldId]| {
            let fields = fields.iter().map(|&id| aspect_of(&self.layouts, id));
            fields.collect::<Result<BTreeSet<_>, _>>()
        };
        let detail = self.pair.row.detail().map(usize::from);
        let [left, right] = self.sides();
        Ok(PairInputs {
            version: self.pair.version,
            row_version: self.pair.row.layout().version(),
            pad: self.pair.pad.map(f64::to_bits),
            ends: [self.left.end()?, self.right.end()?],
            sides: [self.output.aspect_of(left)?, self.output.aspect_of(right)?],
            fields: aspects(self.pair.reads)?,
            detail: aspects(self.pair.detail_reads)?,
            payload: detail.map(|at| self.output.aspect_of(at)).transpose()?,
        })
    }

    fn sides(&self) -> [usize; 2] {
        use worth_query_decl::SettledKey::{Pair, Path};
        match self.pair.row.key() {
            Pair { left, right } => [left.into(), right.into()],
            Path { root } => [root.into(); 2],
        }
    }
}

fn layout<'l>(layouts: &'l Layouts, name: &'static str) -> Result<&'l EntityLayout, Error> {
    layouts
        .get(&TableId::derive(name))
        .ok_or(Error::Undeclared { name })
}

fn aspect_of(layouts: &Layouts, field: FieldId) -> Result<SchemaAspectId, Error> {
    layout(layouts, field.row())?.aspect_of(field.index())
}

impl Joined {
    fn placed(&self) -> (Option<usize>, Vec<usize>) {
        match self.plan {
            IndexPlan::Spatial {
                field, partition, ..
            } => (
                Some(field),
                partition.map(|(at, _)| at).into_iter().collect(),
            ),
            IndexPlan::Ordered { fields, .. } => {
                (None, fields.iter().map(|&at| usize::from(at)).collect())
            }
            IndexPlan::GroupSum { .. }
            | IndexPlan::Interval { .. }
            | IndexPlan::Text { .. }
            | IndexPlan::Postings { .. } => (None, Vec::new()),
        }
    }

    fn end(&self) -> Result<PairEnd, Error> {
        let (area, keys) = self.placed();
        let keys = area.into_iter().chain(keys);
        let (IndexPlan::Spatial { aspect, .. } | IndexPlan::Ordered { aspect, .. }) = self.plan
        else {
            return Err(Error::unsupported(
                self.row.name,
                "a pair joins spatial or ordered indexes",
            ));
        };
        Ok(PairEnd {
            table: self.row.table,
            index: aspect,
            keys: keys
                .map(|at| self.row.aspect_of(at))
                .collect::<Result<_, _>>()?,
            status: self.status,
        })
    }
}

struct Access<'a> {
    inputs: &'a Inputs,
    restricted: bool,
    read: &'a mut DirectRead<'a>,
}

impl Access<'_> {
    fn field<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        row: E::Ref,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        let pair = &self.inputs.pair;
        let declared = pair.reads.contains(&field.id())
            || (self.restricted && pair.detail_reads.contains(&field.id()));
        let layout = layout(&self.inputs.layouts, E::ROW_NAME).map_err(refusal)?;
        if !declared || !layout.holds_fields_of::<E>() {
            return fetch::denied(self.read);
        }
        let Value::Entity(row) = row.to_value().map_err(refusal)? else {
            return fetch::denied(self.read);
        };
        Ok(fetch::field(self.read, layout, row, field)?.0)
    }

    fn linked<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        let input = ProducerDecl::linked_field::<R, T, I>(field);
        match self.inputs.links.iter().find(|(d, _)| *d == input) {
            Some((_, link)) => fetch::linked(self.read, from.id(), *link),
            None => fetch::denied(self.read),
        }
    }
}

/// What decides one pair: declared open fields of either end, or of a
/// settled or authored row whose witnesses are all the pair's, and released
/// projections along declared links.
pub struct PairReads<'a, W: WorthPairProducer> {
    access: Access<'a>,
    producer: PhantomData<fn() -> W>,
}

/// [`PairReads`], and the declared fields under the payload's policy.
pub struct DetailReads<'a, W: WorthPairProducer> {
    access: Access<'a>,
    ends: (EndRef<W::Left>, EndRef<W::Right>),
}

impl<W: WorthPairProducer> PairReads<'_, W> {
    pub fn field<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        row: E::Ref,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        self.access.field(row, field)
    }

    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        self.access.linked::<R, T, I>(from, field)
    }
}

impl<W: WorthPairProducer> DetailReads<'_, W> {
    pub fn left(&self) -> EndRef<W::Left> {
        self.ends.0
    }

    pub fn right(&self) -> EndRef<W::Right> {
        self.ends.1
    }

    pub fn field<E: JoinEnd, T: FieldType, const I: u16>(
        &mut self,
        row: E::Ref,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        self.access.field(row, field)
    }

    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        self.access.linked::<R, T, I>(from, field)
    }
}

fn end_ref<E: JoinEnd>(id: EntityId) -> Result<E::Ref, Unproduced> {
    E::Ref::from_value(&Value::Entity(id)).map_err(refusal)
}

fn payload<W: WorthPairProducer>(
    answer: Result<DetailOf<W::Row>, String>,
) -> Result<Option<Value>, Unproduced> {
    <DetailOf<W::Row> as DetailPayload>::stored(answer).map_err(refusal)
}
