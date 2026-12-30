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
mod pairs;
mod paths;
mod refusal;
pub use refusal::{ProducerStop, Unproduced};
mod settled;
pub use paths::{Below, PathStep, Reached};
mod ranks;
mod reads;
mod rows;
pub use rows::{Endpoint, NamePlan, RowSet, Slot, Target};

use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    EntityDecl, EntityRef, ProducerDecl, ProgramDecl, SettledProducer, WorthEntity, WorthSubject,
};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, ProducerDefect, ProducerLabel, Refusal,
};
use worth_value::{encode_column, InlineBytes, Value};

pub use dispatch::{EarlierReads, ProducerReads};
use reads::Evaluation;
use refusal::codec;

use crate::schema::{aspect_id, ClassSide, EntityLayout, ProducedOutput};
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
    group: Option<(TypeId, worth_query_decl::GroupDecl)>,
    run: Run,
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
    pub(crate) recipes: crate::schema::recipe::Recipes,
    pub(crate) reductions: crate::schema::reduction::Registry,
    pub(crate) settlement: Arc<crate::schema::Settlement>,
    settled: BTreeMap<&'static str, Install>,
    stages: BTreeMap<&'static str, ranks::Projection>,
    footprints: BTreeMap<TableId, ranks::Binding>,
    registered: BTreeMap<&'static str, Registration>,
    /// The first producer, stage or footprint registered twice.
    twice: Option<&'static str>,
}

impl ProducerRegistry {
    pub(crate) fn recipe<P: 'static, W: worth_query_decl::WorthRecipe>(
        &mut self,
        run: impl for<'a> AsyncFn(
                crate::RecipeContext<'a, P>,
                W::Question,
            )
                -> Result<worth_query_decl::Answer<W::Output, W::Rejection>, Error>
            + Send
            + Sync
            + 'static,
    ) {
        if self
            .recipes
            .insert(W::NAME, crate::schema::recipe::install::<P, W>(run))
            .is_some()
        {
            self.twice.get_or_insert(W::NAME);
        }
    }
    /// Registers `produce` as producer `W` over its declared subject. A second
    /// registration of the same producer refuses every open.
    pub(crate) fn register<W: SettledProducer>(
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

    pub(crate) fn register_rows<W: SettledProducer>(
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
        if self.registered.contains_key(W::NAME) {
            self.twice.get_or_insert(W::NAME);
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
            let mut rows = RowSet::new(owner, &admit);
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
            let inline = InlineBytes::try_new(bytes).map_err(codec)?;
            Ok(DerivedOutput::Inline(vec![Value::Bytes(inline)]))
        });
        let registration = Registration {
            decl: W::PRODUCER,
            producer: TypeId::of::<W>(),
            subject: <W::Subject as WorthSubject>::Input::ENTITY,
            group: W::Subject::GROUP.map(|g| (TypeId::of::<W::Subject>(), g)),
            run,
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
                    .filter(|f| matches!(f.mode(), worth_query_decl::FoldMode::Releases { .. }))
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

    fn output(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
        indexes: &BTreeMap<&'static str, crate::schema::LoweredIndex>,
        registration: &Registration,
    ) -> Result<ProducedOutput, Error> {
        let Registration {
            decl, subject, run, ..
        } = registration;
        let name = decl.name();
        self.admit(program, decl, subject)?;
        if !program.parts().producers.contains(decl) {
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
        use worth_query_decl::Read;
        let rows = decl.read_set();
        let manifest = decl.manifest();
        let upstream = decl.upstream();
        let earlier = decl.earlier_outputs();
        let read: BTreeMap<TableId, EntityLayout> = rows
            .iter()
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
        let declared = (rows.iter().copied().chain(decl.emitted()))
            .filter_map(|row| program.entity(row))
            .map(|entity| (entity.table(), *entity))
            .collect();
        let inputs = decl.linked_inputs();
        if inputs.iter().any(|i| i.relation().from() != subject.name()) {
            return Err(Error::ReleaseUnavailable);
        }
        let linked = fetch::links(layouts, &inputs)?;
        let reductions = decl
            .reduction_inputs()
            .into_iter()
            .map(|d| (d.name, (d, aspect_id(d.name, "reduction", 0))))
            .collect();
        let read = reads::Inputs {
            reductions,
            manifest: dispatch::Manifest::lower(&manifest, registration.group.is_some()),
            fields: manifest
                .iter()
                .filter_map(|read| {
                    if let Read::Field(f) | Read::Earlier(f) = read {
                        Some(*f)
                    } else {
                        None
                    }
                })
                .collect(),
            labels: decl.label_fields(),
            subject: *subject,
            linked: linked.clone(),
            declared,
            indexes: manifest
                .iter()
                .filter_map(|input| {
                    let (Read::Probes(index) | Read::ProbesEarlier(index)) = *input else {
                        return None;
                    };
                    let lowered = indexes.get(index.name())?;
                    read.contains_key(&lowered.table)
                        .then_some((index.name(), (*index, *lowered)))
                })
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
            emission_relations: program.parts().relations,
            relations: manifest
                .iter()
                .copied()
                .filter(|input| {
                    matches!(
                        input,
                        Read::Outgoing(_)
                            | Read::Incoming(_)
                            | Read::Predecessor(_)
                            | Read::Disputes(_)
                    )
                })
                .collect(),
            reaches: manifest
                .iter()
                .filter_map(|input| {
                    if let Read::Reaches(reach) = input {
                        Some(**reach)
                    } else {
                        None
                    }
                })
                .collect(),
            outputs: self
                .registered
                .iter()
                .filter(|(name, _)| upstream.contains(name) || earlier.contains(name))
                .map(|(&name, r)| (name, (r.subject, r.producer)))
                .collect(),
        };
        let emitted_tables: std::collections::BTreeSet<TableId> = program
            .parts()
            .producers
            .iter()
            .flat_map(|p| p.emitted())
            .filter_map(|name| program.entity(name).map(|e| e.table()))
            .collect();
        let earlier_read = decl.earlier_reads(|name| {
            program
                .entity(name)
                .is_some_and(|row| emitted_tables.contains(&row.table()))
        });
        use crate::schema::IndexPlan;
        let probeable = |i: &crate::schema::LoweredIndex| {
            matches!(
                read.layouts.get(&i.table).and_then(|l| l.class),
                Some(ClassSide::Child { .. })
            ) && match i.plan {
                IndexPlan::Postings { .. } => emitted_tables.contains(&i.table),
                IndexPlan::Ordered { .. }
                | IndexPlan::Interval { .. }
                | IndexPlan::Spatial { .. } => true,
                IndexPlan::Text { .. } => false,
                IndexPlan::Reduction { .. } => true,
            }
        };
        let dynamic_index = !read.reductions.is_empty()
            || read.indexes.values().any(|(_, i)| {
                probeable(i) && (i.derived_input || emitted_tables.contains(&i.table))
            });
        let authored_index = !dynamic_index && read.indexes.values().any(|(_, i)| probeable(i));
        use worth_relational::{EdgeDirection, Observed, Reach};
        let mut observations = Vec::new();
        for (_, aspect) in read.reductions.values() {
            observations.push((Observed::Index(*aspect), Reach::Settled));
        }
        for input in earlier {
            observations.push((
                Observed::Aspect(aspect_id(input, "produced", 0)),
                Reach::EarlierRanks,
            ));
        }
        for input in upstream {
            observations.push((
                Observed::Aspect(aspect_id(input, "produced", 0)),
                Reach::Settled,
            ));
        }
        for input in rows {
            let own = decl.emitted().any(|table| table == input);
            if own && decl.rank().is_none() {
                continue;
            }
            if let Some(row) = program.entity(input)
                && let Some(layout) = read.layouts.get(&row.table())
            {
                let reach = |derived_input| {
                    if earlier_read(input, derived_input) {
                        Reach::EarlierRanks
                    } else {
                        Reach::Settled
                    }
                };
                observations.push((Observed::Names(row.table()), reach(false)));
                // The writer can supply a prefix before an unrelated formula
                // settles. Follow each declared field to its own supplier.
                let rank = decl
                    .rank()
                    .into_iter()
                    .flat_map(|(rank, owner)| [rank, owner]);
                for field in read
                    .fields
                    .iter()
                    .copied()
                    .chain(rank)
                    .filter(|f| f.row() == input)
                {
                    let id = layout.aspect_of(field.index())?;
                    let computed = layout
                        .fields
                        .get(field.index())
                        .is_some_and(worth_query_decl::FieldDecl::is_computed);
                    observations.push((Observed::Aspect(id), reach(computed)));
                }
                for clause in &manifest {
                    if let Read::Evaluates(field) = clause
                        && field.row() == input
                    {
                        let id = layout
                            .evaluated
                            .get(&field.index())
                            .ok_or(Error::unsupported(input, "a formula field"))?;
                        observations.push((Observed::Aspect(*id), reach(true)));
                    }
                }
                for (_, i) in read
                    .indexes
                    .values()
                    .filter(|(_, i)| i.table == row.table() && probeable(i))
                {
                    match i.plan {
                        IndexPlan::Ordered { aspect, .. }
                        | IndexPlan::Interval { aspect, .. }
                        | IndexPlan::Spatial { aspect, .. }
                        | IndexPlan::Postings { aspect, .. } => {
                            observations.push((Observed::Index(aspect), reach(i.derived_input)))
                        }
                        IndexPlan::Text { .. } => {}
                        IndexPlan::Reduction { aspect, .. } => {
                            observations.push((Observed::Index(aspect), reach(i.derived_input)))
                        }
                    }
                }
            } else if let Some(relation) =
                program.parts().relations.iter().find(|r| r.name() == input)
            {
                // Feedback through a downstream relation is strict so a
                // same-rank reader cannot wait for its own result.
                let feedback = decl.rank().is_some()
                    && self.registered.values().any(|writer| {
                        writer.decl.rank().is_some()
                            && (writer.decl.upstream().contains(&name)
                                || writer.decl.footprint_source() == Some(name))
                            && writer.decl.emitted().any(|table| table == input)
                    });
                let reach = if own || feedback {
                    Reach::EarlierRanks
                } else {
                    Reach::Settled
                };
                observations.push((
                    Observed::Edges {
                        relation: relation.kind().get(),
                        direction: EdgeDirection::Both,
                    },
                    reach,
                ));
            }
        }
        let run = run.clone();
        let settlement = self.settlement.clone();
        let mut derived = DerivedDecl::tracked(aspect, move |reads, entity| {
            let tracked = std::cell::RefCell::new(reads);
            let mut reads = Evaluation::new(&tracked, &read, entity);
            // An untracked snapshot read is an input nothing declared.
            let undeclared = |_| ProducerDefect::Undeclared.into();
            settlement.confine(undeclared, || run(&mut reads, entity))
        })
        .labelled(ProducerLabel {
            producer: name,
            field: None,
        })
        .with_version(decl.version());
        for (_, input) in linked {
            derived = derived.linked_input(input);
        }
        for (input, reach) in observations {
            derived = derived.observes(input, reach);
        }
        if decl.observes_departures() {
            derived = derived.reads_departing();
        }
        if dynamic_index {
            derived = derived.reads_indexes();
        } else if authored_index {
            derived = derived.reads_authored_indexes();
        }
        for target in decl.target_set() {
            derived = derived.targets(target.table());
        }
        for target in decl.emitted() {
            if let Some(entity) = program.entity(target) {
                let (key, wide) = entity
                    .emission_key()
                    .ok_or(Error::unsupported(name, "missing emission key"))?;
                derived = derived.emits(entity.table()).emission_key(
                    (entity.table(), entity.name()),
                    key.fingerprint,
                    wide.then(|| aspect_id(entity.name(), "emitted-key", 0)),
                    key.life == worth_query_decl::KeyLife::Owner,
                );
                for field in entity.field_decls() {
                    if let Some(bound) = field.linked_relation() {
                        let link = program
                            .parts()
                            .relations
                            .iter()
                            .find(|r| r.name() == bound)
                            .ok_or(Error::Undeclared { name: bound })?;
                        derived = derived
                            .emits_link(link.kind().get())
                            .reference_field(link.kind().get(), field.name());
                    }
                }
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
                derived = derived
                    .emits_link(link.kind().get())
                    .reference_field(link.kind().get(), link.name());
            }
        }
        let mut table = subject.table();
        let group = if let Some((subject_type, group)) = registration.group {
            let layout = layouts.get(&table).ok_or(Error::Undeclared { name })?;
            let Some(ClassSide::Child { via, owner }) = layout.class else {
                return Err(Error::unsupported(
                    name,
                    "groups require a co-disclosed child",
                ));
            };
            if owner != group.owner.table()
                || program.entity(subject.name()) != Some(subject)
                || decl.rank().is_some()
                || !decl.linked_inputs().is_empty()
                || group.fields.iter().any(|&pos| {
                    subject
                        .field_decls()
                        .get(usize::from(pos))
                        .is_none_or(|field| {
                            let shape = field.shape();
                            shape.is_optional() || !shape.is_key() || !shape.kind().is_ordered()
                        })
                })
            {
                return Err(Error::unsupported(
                    name,
                    "invalid group subject or scheduling contract",
                ));
            }
            let fields = group
                .fields
                .iter()
                .map(|&pos| layout.aspect_of(usize::from(pos)))
                .collect::<Result<_, _>>()?;
            let inputs = worth_relational::GroupInputs {
                name: group.name,
                row: table,
                owner,
                via: layout.aspect_of(via)?,
                fields,
                components: group
                    .components
                    .map(|c| lower_components(c, program, layouts, layout, owner))
                    .transpose()?,
                output: aspect_id(group.name, "occupancy", 0),
                reference: aspect_id(group.name, "owner", 0),
                key: aspect_id(group.name, "key", 0),
            };
            table = TableId::derive(group.name);
            derived = derived.observes(Observed::Aspect(inputs.key), Reach::Settled);
            Some((subject_type, inputs))
        } else {
            None
        };
        Ok(ProducedOutput {
            group,
            meter: None,
            producer: name,
            table,
            aspect: AspectDecl::fields(aspect, table, &[policy]),
            derived,
        })
    }
}

fn lower_components(
    decl: worth_query_decl::ComponentDecl,
    program: &ProgramDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    member: &EntityLayout,
    owner: TableId,
) -> Result<worth_relational::ComponentInputs, Error> {
    use worth_query_decl::ComponentJoin;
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
                let Some(ClassSide::Child { via, owner: parent }) = layout.class else {
                    return Err(Error::unsupported(
                        name,
                        "components require co-disclosed links",
                    ));
                };
                if owner != parent
                    || program.entity(name) != Some(&row)
                    || inputs.links.contains_key(&row.table())
                {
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
