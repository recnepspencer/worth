//! Tier-one producers: required outputs the spine settles inside the
//! commit that changes what they read, before it publishes, as one row
//! aspect of each row of the entity they are registered over. A required
//! producer's refusal refuses the whole commit; coupled producers settle
//! in the same commit, over the same rows, or not at all. The program
//! declares them; the home is given their implementations, and refuses to
//! open while one the program requires has none. A producer reads only
//! its subject row and the rows disclosed with the same owner, so its
//! output, disclosed with that row, never carries what another row's scope
//! withholds.

mod names;
mod ranks;
mod reads;
mod rows;
pub use rows::{Emit, Endpoint, NamePlan, RowSet, Slot};

use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    EntityDecl, EntityRef, ProducerDecl, ProgramDecl, WorthEntity, WorthProducer,
};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Unproduced};
use worth_value::{encode_column, InlineBytes, Value};

pub use reads::ProducerReads;

use crate::schema::{aspect_id, ClassSide, EntityLayout, ProducedOutput};
use crate::Error;

/// One producer's implementation, its output type and subject erased.
type Run = Arc<
    dyn Fn(&mut ProducerReads<'_, '_, '_>, EntityId) -> Result<DerivedOutput, Unproduced>
        + Send
        + Sync,
>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Production {
    Scalar,
    Rows,
    TerminalRows(u16),
}

struct Registration {
    decl: ProducerDecl,
    /// The producer type, so only a stage registered for that very type
    /// binds to it.
    producer: TypeId,
    /// The exact declaration of the subject entity, which the program
    /// must declare identically.
    subject: EntityDecl,
    run: Run,
    production: Production,
}

/// One shared order per subject table. Its owner is the table's
/// disclosure owner, already bound to one cluster by the spine.
struct Order {
    field: SchemaAspectId,
    owner: SchemaAspectId,
    index: ProducedOutput,
}

/// The producer implementations a home is opened with, by name.
#[derive(Default)]
pub(crate) struct ProducerRegistry {
    #[cfg(debug_assertions)]
    pub(crate) settlement: Arc<crate::schema::Settlement>,
    stages: BTreeMap<&'static str, ranks::Projection>,
    footprints: BTreeMap<TableId, (EntityDecl, ranks::Binding)>,
    registered: BTreeMap<&'static str, Registration>,
    /// The first producer, stage or footprint registered twice.
    twice: Option<&'static str>,
}

impl ProducerRegistry {
    /// Registers `produce` as producer `W` over the rows of `E`; a second
    /// registration of the same producer refuses every open.
    pub(crate) fn register<W: WorthProducer, E: WorthEntity>(
        &mut self,
        produce: impl Fn(&mut ProducerReads<'_, '_, '_>, EntityRef<E>) -> Result<W::Output, Unproduced>
            + Send
            + Sync
            + 'static,
    ) {
        self.register_rows::<W, E>(Production::Scalar, move |reads, id, _| produce(reads, id));
    }

    pub(crate) fn register_rows<W: WorthProducer, E: WorthEntity>(
        &mut self,
        production: Production,
        produce: impl Fn(
                &mut ProducerReads<'_, '_, '_>,
                EntityRef<E>,
                &mut RowSet<W>,
            ) -> Result<W::Output, Unproduced>
            + Send
            + Sync
            + 'static,
    ) {
        if self.registered.contains_key(W::NAME) {
            self.twice.get_or_insert(W::NAME);
            return;
        }
        let run: Run = Arc::new(move |reads, entity| {
            let id = EntityRef::<E>::new(entity).map_err(refusal)?;
            let mut rows = RowSet::new();
            let value = produce(reads, id, &mut rows)?;
            rows.finish(reads)?;
            let bytes = encode_column(&value).map_err(refusal)?.into_vec();
            let inline = InlineBytes::try_new(bytes).map_err(refusal)?;
            Ok(DerivedOutput::Inline(vec![Value::Bytes(inline)]))
        });
        let registration = Registration {
            decl: W::PRODUCER,
            producer: TypeId::of::<W>(),
            subject: E::ENTITY,
            run,
            production,
        };
        self.registered.insert(W::NAME, registration);
    }

    /// The output aspects and derived declarations of every registered
    /// producer, once every producer `program` requires is registered.
    pub(crate) fn outputs(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
        indexes: &BTreeMap<&'static str, crate::schema::LoweredIndex>,
    ) -> Result<Vec<ProducedOutput>, Error> {
        if let Some(name) = self.twice {
            return Err(Error::unsupported(name, "is registered twice on one home"));
        }
        for decl in program.parts().producers.iter().filter(|d| d.is_required()) {
            if !self.registered.contains_key(decl.name()) {
                return Err(Error::ProducerUnregistered {
                    producer: decl.name(),
                });
            }
        }
        let orders = self.orders(program, layouts)?;
        let mut outputs = Vec::new();
        for registration in self.registered.values() {
            let mut output = self.output(program, layouts, indexes, registration)?;
            if let Some((rank, _, stage)) = registration.decl.rank() {
                let order = program
                    .entity(rank.row())
                    .and_then(|row| orders.get(&row.table()))
                    .ok_or(Error::Undeclared { name: rank.row() })?;
                output.derived = if registration.decl.automatic_stage() {
                    let inputs = registration
                        .decl
                        .upstream()
                        .iter()
                        .map(|name| aspect_id(name, "produced", 0))
                        .collect::<Vec<_>>();
                    let tables = registration
                        .decl
                        .read_set()
                        .iter()
                        .filter_map(|name| program.entity(name).map(|e| e.table()))
                        .collect::<Vec<_>>();
                    output
                        .derived
                        .ranked_auto(order.field, order.owner, &tables, &inputs)
                } else {
                    output.derived.ranked(order.field, order.owner, stage)
                };
            }
            self.bind_projection(registration, &mut output)?;
            outputs.push(output);
        }
        outputs.extend(orders.into_values().map(|order| order.index));
        Ok(outputs)
    }

    fn output(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
        indexes: &BTreeMap<&'static str, crate::schema::LoweredIndex>,
        registration: &Registration,
    ) -> Result<ProducedOutput, Error> {
        let Registration {
            decl,
            subject,
            run,
            production,
            ..
        } = registration;
        let name = decl.name();
        self.admit(program, decl, subject)?;
        if !decl.automatic_stage() && !decl.upstream().is_empty() {
            return Err(Error::unsupported(
                name,
                "after requires automatic ranked stages",
            ));
        }
        if !program.parts().producers.contains(decl)
            || (*production == Production::Scalar) != decl.emitted().next().is_none()
        {
            return Err(Error::unsupported(
                name,
                "use produce_rows for a declared row writer and produce for a scalar producer",
            ));
        }
        let emitted = decl
            .emitted()
            .filter_map(|target| program.entity(target))
            .map(|entity| {
                let layout = layouts
                    .get(&entity.table())
                    .ok_or(Error::unsupported(name, "unknown emitted entity"))?;
                Ok((entity.table(), layout.clone()))
            })
            .collect::<Result<_, Error>>()?;
        let read: BTreeMap<TableId, EntityLayout> = (decl.read_set().iter())
            .filter_map(|row| program.entity(row))
            .filter_map(|entity| layouts.get(&entity.table()))
            .map(|layout| (layout.table, layout.clone()))
            .collect();
        if !read.contains_key(&subject.table()) {
            return Err(Error::unsupported(
                name,
                "a required producer settles over the rows of a branch entity it reads",
            ));
        }
        // The output discloses as strictly as the strictest field it may
        // read, folded when the program was assembled; the registration
        // above admitted a required producer only.
        let policy = (program.produced_policy(name)).ok_or(Error::unsupported(
            name,
            "only a required producer settles in the commit",
        ))?;
        let aspect = aspect_id(name, "produced", 0);
        let declared = (decl.read_set().iter().copied().chain(decl.emitted()))
            .filter_map(|row| program.entity(row))
            .map(|entity| (entity.table(), *entity))
            .collect();
        let read = reads::Inputs {
            subject: *subject,
            declared,
            indexes: (program.indexes().iter())
                .filter_map(|decl| Some((decl.name(), (*decl, *indexes.get(decl.name())?))))
                .filter(|(_, (_, i))| read.contains_key(&i.table))
                .collect(),
            layouts: read,
            emitted,
            naming: program.parts().naming,
            schemes: (program.parts().naming.iter())
                .map(|scheme| {
                    let lowered = crate::schema::lower_scheme(program, scheme)?;
                    Ok((scheme.name(), (lowered.id(), *scheme)))
                })
                .collect::<Result<_, Error>>()?,
            relations: program.parts().relations,
            outputs: self
                .registered
                .iter()
                .map(|(&name, r)| (name, r.subject))
                .collect(),
        };
        let emitted_tables: std::collections::BTreeSet<TableId> = program
            .parts()
            .producers
            .iter()
            .flat_map(|p| p.emitted())
            .filter_map(|name| program.entity(name).map(|e| e.table()))
            .collect();
        let probeable = |i: &crate::schema::LoweredIndex| {
            matches!(
                read.layouts.get(&i.table).and_then(|l| l.class),
                Some(ClassSide::Child { .. })
            ) && matches!(
                i.plan,
                crate::schema::IndexPlan::Ordered { .. }
                    | crate::schema::IndexPlan::Interval { .. }
                    | crate::schema::IndexPlan::Spatial { .. }
            )
        };
        let dynamic_index = read
            .indexes
            .values()
            .any(|(_, i)| probeable(i) && (i.derived_input || emitted_tables.contains(&i.table)));
        let authored_index = !dynamic_index && read.indexes.values().any(|(_, i)| probeable(i));
        let run = run.clone();
        #[cfg(debug_assertions)]
        let settlement = self.settlement.clone();
        let mut derived = DerivedDecl::tracked(aspect, move |reads, entity| {
            let mut reads = ProducerReads::new(reads, &read, (name, entity));
            #[cfg(debug_assertions)]
            let _scope = settlement.enter();
            run(&mut reads, entity)
        });
        if let Production::TerminalRows(stage) = *production {
            derived = derived.terminal_rows(stage);
        }
        if dynamic_index {
            derived = derived.reads_indexes();
        } else if authored_index {
            derived = derived.reads_authored_indexes();
        }
        for target in decl.emitted() {
            if let Some(entity) = program.entity(target) {
                derived = derived.emits(entity.table()).disclose_emissions();
                if let Some(class) = entity.disclosure_owner() {
                    let layout = layouts
                        .get(&entity.table())
                        .ok_or(Error::Undeclared { name })?;
                    derived =
                        derived.disclosed_emission(entity.table(), layout.aspect_of(class.via())?);
                }
            } else if let Some(link) = program
                .parts()
                .relations
                .iter()
                .find(|r| r.name() == target)
            {
                derived = derived.emits_link(link.kind().get());
            }
        }
        Ok(ProducedOutput {
            producer: name,
            table: subject.table(),
            aspect: AspectDecl::fields(aspect, subject.table(), &[policy]),
            derived,
        })
    }

    /// Refuses a registration the commit cannot settle: a producer that is
    /// not required, settles over an entity declared otherwise than the
    /// program declares it, reads an entity outside its subject's
    /// co-disclosure class, or is coupled to one over other rows.
    fn admit(
        &self,
        program: &ProgramDecl,
        decl: &ProducerDecl,
        subject: &EntityDecl,
    ) -> Result<(), Error> {
        let name = decl.name();
        if program.entity(subject.name()) != Some(subject) {
            return Err(Error::unsupported(
                name,
                "a producer's subject is declared otherwise than the program declares it",
            ));
        }
        if !decl.is_required() {
            return Err(Error::unsupported(name, "only a required producer settles in the commit; memoize a fresh one with PinnedSnapshot::produce"));
        }
        if !decl.read_set().contains(&subject.name()) {
            return Err(Error::unsupported(
                name,
                "a required producer settles over the rows of an entity it reads",
            ));
        }
        let class = |entity: &'static str| {
            let mut root = entity;
            for _ in 0..self.registered.len() {
                let Some(parent) = self
                    .registered
                    .values()
                    .find(|reg| reg.decl.emitted().any(|e| e == root))
                else {
                    break;
                };
                root = parent.subject.name();
            }
            program
                .entity(root)
                .and_then(EntityDecl::disclosure_owner)
                .map_or(root, |owner| owner.owner())
        };
        if (decl.read_set().iter()).any(|read| class(read) != class(subject.name())) {
            return Err(Error::unsupported(
                name,
                "a required producer's output is disclosed with its subject row, so it reads only that row's entity and those disclosed with the same owner",
            ));
        }
        for partner in decl.coupled_with() {
            let over = self.registered.get(partner).map(|other| &other.subject);
            if over.is_some_and(|other| other != subject) {
                return Err(Error::unsupported(
                    name,
                    "coupled producers settle together, over the rows of one entity",
                ));
            }
        }
        Ok(())
    }
}

fn refusal(error: impl std::fmt::Display) -> Unproduced {
    Unproduced::refused(error.to_string())
}
