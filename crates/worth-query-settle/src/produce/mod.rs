//! Tier-one producers: required outputs the spine settles inside the
//! commit that changes what they read, before it publishes, as one row
//! aspect of each row of the entity they are registered over. A required
//! producer's refusal aborts the entire commit. The program declares the
//! inputs and the home supplies each implementation. A missing registration
//! prevents the home from opening. Cross-class inputs
//! require an explicit linked public projection, of an authored row or of
//! one another producer emits: that writer then settles first.

mod admission;
mod departing;
pub use departing::Departing;
mod dispatch;
mod fetch;
mod fold;
mod names;
pub use worth_query_decl::Followed;
mod pairs;
mod paths;
mod refusal;
pub use refusal::{ProducerStop, Unproduced};
mod settled;
mod shared;
pub use paths::{Below, PathStep, Reached};
mod ranks;
mod reads;
mod rows;
pub use rows::{NamePlan, RowSet, Slot};

use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::lowering::{EntityDecl, SettledProducer, WorthEntity, WorthSubject};
use worth_query_decl::{lowering::ProducerDecl, EntityRef, ProgramDecl};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, ProducerDefect, ProducerLabel, Refusal,
};
use worth_value::{encode_column, RawBytes, Value};

pub use dispatch::{EarlierReads, ProducerReads};
use reads::Evaluation;
use refusal::codec;

use crate::schema::{aspect_id, EntityLayout, ProducedOutput};
use crate::Error;

type Layouts = BTreeMap<TableId, EntityLayout>;
type LoweredIndexes = BTreeMap<&'static str, crate::schema::LoweredIndex>;
/// Binds a path or pair producer's callbacks to the opened program.
type Install = Box<
    dyn Fn(&ProgramDecl, &Layouts, &LoweredIndexes) -> Result<ProducedOutput, Error> + Send + Sync,
>;

/// One producer's implementation, its output type and subject erased.
type Run = Arc<
    dyn Fn(
            &mut Evaluation<'_, '_, '_>,
            EntityId,
        ) -> Result<DerivedOutput, worth_relational::Unproduced>
        + Send
        + Sync,
>;

struct Registration {
    decl: ProducerDecl,
    /// The producer type, so only a stage registered for that very type
    /// binds to it.
    producer: TypeId,
    /// The exact declaration of the subject entity, which the program
    /// must declare identically.
    subject: EntityDecl,
    group: Option<(TypeId, worth_query_decl::lowering::GroupDecl)>,
    run: Run,
    say: fn(&Refusal) -> Option<String>,
}

/// One shared order per subject table. Its owner is the table's
/// disclosure owner, already bound to one cluster by the spine.
struct Order {
    field: SchemaAspectId,
    owner: SchemaAspectId,
    index: ProducedOutput,
}

/// The producer implementations a home is opened with, by name.
pub struct SettlementBindings {
    rules: crate::rules::RuleRegistry,
    reductions: crate::schema::reduction::Registry,
    settlement: Arc<crate::schema::SettlementConfinement>,
    shared: shared::Evaluations,
    settled: BTreeMap<&'static str, Install>,
    stages: BTreeMap<&'static str, ranks::Projection>,
    footprints: BTreeMap<TableId, ranks::Binding>,
    registered: BTreeMap<&'static str, Registration>,
    /// The first producer, stage or footprint registered twice.
    twice: Option<&'static str>,
}

impl Default for SettlementBindings {
    fn default() -> Self {
        Self {
            settlement: Arc::new(crate::schema::SettlementConfinement::new()),
            rules: crate::rules::RuleRegistry::default(),
            reductions: crate::schema::reduction::Registry::default(),
            shared: BTreeMap::new(),
            settled: BTreeMap::new(),
            stages: BTreeMap::new(),
            footprints: BTreeMap::new(),
            registered: BTreeMap::new(),
            twice: None,
        }
    }
}

impl SettlementBindings {
    pub fn register_reductions<P: worth_query_decl::lowering::ProgramScope>(&mut self) {
        P::register_reductions(&mut self.reductions);
    }

    pub fn bind(&mut self, binding: worth_query_decl::lowering::RuleBinding) {
        self.rules.bind(binding);
    }

    /// Admit every binding before lowering under the program's governed policy.
    pub fn finish_governed<P: worth_query_decl::WorthProgram, E: From<Error>>(
        &self,
        transitions: Option<worth_authz::Ability>,
        check_host: impl FnOnce(&ProgramDecl) -> Result<(), E>,
    ) -> Result<(ProgramDecl, crate::schema::Lowered), E> {
        let program = ProgramDecl::of::<P>().map_err(Error::from)?;
        check_host(&program)?;
        self.rules.admit(&program)?;
        let governed = program.governed(&P::authorization());
        let outputs = |layouts: &_, indexes: &_| self.outputs(&program, layouts, indexes);
        let lowered = crate::schema::Lowered::lower(
            &program,
            governed.policy().clone(),
            self.settlement.clone(),
            &self.reductions,
            (transitions, &outputs, &self.rules),
        )?;
        Ok((program, lowered))
    }

    /// Registers `produce` as producer `W` over its declared subject. A second
    /// registration of the same producer refuses every open.
    pub fn register<W: SettledProducer>(
        &mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) {
        self.register_rows::<W>(move |reads, id, _| produce(reads, id));
    }

    pub fn register_rows<W: SettledProducer>(
        &mut self,

        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
                &mut RowSet<W>,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) {
        if self.registered.contains_key(W::PRODUCER.name()) {
            self.twice.get_or_insert(W::PRODUCER.name());
            return;
        }
        let run: Run = Arc::new(move |reads, entity| {
            let (id, owner) = if W::Subject::GROUP.is_some() {
                let (owner, key, members) = reads.reads.borrow_mut().group_subject()?;
                let id = W::Subject::bind(owner, &key).map_err(codec)?;
                reads.group = Some((TypeId::of::<W::Subject>(), owner, key, members));
                (id, owner)
            } else {
                let owner = reads.output_owner(
                    EntityRef::<<W::Subject as WorthSubject>::Input>::new(entity).map_err(codec)?,
                )?;
                (W::Subject::bind(entity, &[]).map_err(codec)?, owner)
            };
            let (tracked, inputs) = (reads.reads, reads.inputs);
            let admit = move |table: TableId, id: EntityId| {
                if id.table() != table || !inputs.layouts.contains_key(&table) {
                    return Err(ProducerDefect::Undeclared.into());
                }
                tracked.borrow_mut().admit_origin(id)
            };
            let mut rows = RowSet::new(owner, &admit, &inputs.schemes);
            let value = dispatch::evaluate(
                &inputs.manifest,
                dispatch::Source::Ordinary(reads),
                |access| produce(access, id, &mut rows),
            );
            if let Some(stop) = rows.failure() {
                return Err(stop.into());
            }
            let value = match value? {
                Ok(value) => value,
                Err(refusal) => {
                    return Err(worth_relational::Unproduced::Refused(Refusal::encode(
                        &refusal,
                    )?))
                }
            };
            rows.finish(reads)?;
            let bytes = encode_column(&value).map_err(codec)?.into_vec();
            let inline = RawBytes::try_new(bytes).map_err(codec)?;
            Ok(DerivedOutput::Inline(vec![Value::Bytes(inline)]))
        });
        let registration = Registration {
            decl: W::PRODUCER,
            say: |reason| reason.decode::<W::Refusal>().ok().map(|r| r.to_string()),
            producer: TypeId::of::<W>(),
            subject: <W::Subject as WorthSubject>::Input::ENTITY,
            group: W::Subject::GROUP.map(|g| (TypeId::of::<W::Subject>(), g)),
            run,
        };
        self.registered.insert(W::PRODUCER.name(), registration);
    }

    /// The output aspects and derived declarations of every registered
    /// producer, once every producer `program` requires is registered.
    fn outputs(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
        indexes: &BTreeMap<&'static str, crate::schema::LoweredIndex>,
    ) -> Result<Vec<ProducedOutput>, Error> {
        if let Some(name) = self.twice {
            return Err(Error::unsupported(name, "is registered twice on one home"));
        }
        let parts = program.parts();
        let required = parts
            .producers
            .iter()
            .filter(|d| d.is_required())
            .map(ProducerDecl::name)
            .chain(
                parts
                    .folds
                    .iter()
                    .filter(|f| {
                        matches!(
                            f.mode(),
                            worth_query_decl::lowering::FoldMode::Releases { .. }
                        )
                    })
                    .map(|f| f.name()),
            )
            .chain(parts.path_producers.iter().map(|path| path.name()))
            .chain(parts.pair_producers.iter().map(|pair| pair.name()));
        for producer in required {
            if !self.registered.contains_key(producer) && !self.settled.contains_key(producer) {
                return Err(Error::ProducerUnregistered { producer });
            }
        }
        let orders = self.orders(program, layouts)?;
        let mut outputs = Vec::new();
        for registration in self.registered.values() {
            let mut output = self.output(program, layouts, indexes, registration)?;
            if let Some((rank, via)) = registration.decl.rank() {
                let order = program
                    .entity(rank.row())
                    .and_then(|row| orders.get(&row.table()))
                    .ok_or(Error::Undeclared { name: rank.row() })?;
                let owner = order.owner_for(registration, layouts, rank, via)?;

                output.derived = output.derived.ranked(order.field, owner);
                if let Some(reason) = registration.decl.global_reason() {
                    output.derived = output.derived.global_barrier(reason);
                }
            }
            self.bind_projection(registration, &mut output)?;
            outputs.push(output);
        }
        for install in self.settled.values() {
            outputs.push(install(program, layouts, indexes)?);
        }
        outputs.extend(orders.into_values().map(|order| order.index));
        Ok(outputs)
    }
}
mod output;

fn lower_components(
    decl: worth_query_decl::lowering::ComponentDecl,
    program: &ProgramDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    member: &EntityLayout,
    owner: TableId,
) -> Result<worth_relational::ComponentInputs, Error> {
    use worth_query_decl::lowering::ComponentJoin;
    let mut inputs = worth_relational::ComponentInputs {
        prescribed: decl
            .prescribed
            .map(|p| member.aspect_of(usize::from(p)))
            .transpose()?,
        ..Default::default()
    };
    for &join in decl.joins {
        match join {
            ComponentJoin::Relation(edge) => {
                if !program.parts().relations.contains(&edge)
                    || !inputs.relations.insert(edge.kind().get())
                {
                    return Err(Error::unsupported(
                        edge.name(),
                        "unknown or repeated component relation",
                    ));
                }
            }
            ComponentJoin::Link {
                row,
                from,
                to,
                participates,
            } => {
                let name = row.name();
                let layout = layouts
                    .get(&row.table())
                    .ok_or(Error::Undeclared { name })?;
                let Some((via, parent)) = layout.class_parent() else {
                    return Err(Error::unsupported(
                        name,
                        "components require co-disclosed links",
                    ));
                };
                if owner != parent || inputs.links.contains_key(&row.table()) {
                    return Err(Error::unsupported(
                        name,
                        "invalid or repeated component link",
                    ));
                }
                let field = |pos| layout.aspect_of(usize::from(pos));
                inputs.links.insert(
                    row.table(),
                    worth_relational::LinkInputs {
                        via: layout.aspect_of(via)?,
                        from: field(from)?,
                        to: field(to)?,
                        participates: participates.map(field).transpose()?,
                    },
                );
            }
        }
    }
    Ok(inputs)
}
