//! Bind the admitted input set to a tracked output and its emission rules.
use super::{
    aspect_id, dispatch, fetch, lower_components, reads, BTreeMap, EntityLayout, Error, Evaluation,
    ProducedOutput, ProgramDecl, Registration, SettlementBindings, TableId,
};
use worth_relational::{AspectDecl, DerivedDecl, ProducerDefect, ProducerLabel};

mod observations;
use worth_relational::{Observed, Reach};

impl SettlementBindings {
    pub(super) fn output(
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
        let mut inputs = decl.inputs();
        self.admit(program, decl, subject, &inputs)?;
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
        let rows = &inputs.rows;
        let read: BTreeMap<TableId, EntityLayout> = rows
            .iter()
            .filter_map(|row| program.entity(row))
            .filter_map(|entity| layouts.get(&entity.table()))
            .map(|layout| (layout.table(), layout.clone()))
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
        let links = &inputs.linked;
        if links.iter().any(|i| i.relation().from() != subject.name()) {
            return Err(Error::ReleaseUnavailable);
        }
        let linked = fetch::links(layouts, links)?;
        let reductions = inputs
            .reductions
            .iter()
            .copied()
            .map(|d| (d.name, (d, aspect_id(d.name, "reduction", 0))))
            .collect();
        // A followed field grants resolution under its own scheme, never
        // general field access to the foreign table.
        let mut projections = BTreeMap::new();
        for field in &inputs.fields {
            let layout = fetch::layout(&read, field.row())?;
            let Some(source) = layout.fields().get(field.index()) else {
                continue;
            };
            if matches!(source.pick(), Some((_, _, Some(_)))) {
                let scheme = source.name_scheme().ok_or(Error::Undeclared { name })?;
                let named = fetch::layout(layouts, scheme.entity())?;
                projections.insert(*field, crate::schema::released(named)?);
            }
        }
        let read = reads::Inputs {
            projections,
            shared: self.shared_inputs(decl.shared())?,
            reductions,
            manifest: dispatch::Manifest::lower(&inputs.manifest, registration.group.is_some()),
            fields: std::mem::take(&mut inputs.fields),
            labels: decl.label_fields(),
            subject: *subject,
            linked: linked.clone(),
            declared,
            indexes: inputs
                .indexes
                .iter()
                .copied()
                .filter_map(|index| {
                    let lowered = indexes.get(index.name())?;
                    read.contains_key(&lowered.table())
                        .then_some((index.name(), (*index, *lowered)))
                })
                .collect(),
            layouts: read,
            emitted,
            schemes: program
                .naming_schemes()
                .iter()
                .map(|scheme| {
                    let lowered = crate::schema::lower_scheme(program, scheme)?;
                    Ok((scheme.name(), (lowered.id(), *scheme)))
                })
                .collect::<Result<_, Error>>()?,
            emission_relations: program.parts().relations,
            relations: std::mem::take(&mut inputs.relations),
            reaches: std::mem::take(&mut inputs.reaches),
            outputs: self
                .registered
                .iter()
                .filter(|(name, _)| inputs.upstream.contains(name) || inputs.earlier.contains(name))
                .map(|(&name, r)| (name, (r.subject, r.producer)))
                .collect(),
        };
        let observations = self.observations(program, decl, &read, &inputs)?;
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
        .with_version(decl.version())
        .with_refusal_text(registration.say);
        for (_, input) in linked {
            derived = derived.linked_input(input);
        }
        for (input, reach) in observations.edges {
            derived = derived.observes(input, reach);
        }
        if inputs.departures {
            derived = derived.reads_departing();
        }
        if observations.dynamic_index {
            derived = derived.reads_indexes();
        } else if observations.authored_index {
            derived = derived.reads_authored_indexes();
        }
        let mut derived = emissions(derived, program, decl, layouts)?;
        let mut table = subject.table();
        let group = if let Some((subject_type, group)) = registration.group {
            let layout = layouts.get(&table).ok_or(Error::Undeclared { name })?;
            let Some((via, owner)) = layout.class_parent() else {
                return Err(Error::unsupported(
                    name,
                    "groups require a co-disclosed child",
                ));
            };
            if owner != group.owner.table() || decl.rank().is_some() || !links.is_empty() {
                return Err(Error::unsupported(
                    name,
                    "invalid group subject or scheduling contract",
                ));
            }
            group.check_fields(subject, program.parts().entities)?;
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

fn emissions(
    mut derived: DerivedDecl,
    program: &ProgramDecl,
    decl: &worth_query_decl::lowering::ProducerDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
) -> Result<DerivedDecl, Error> {
    let name = decl.name();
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
                key.life == worth_query_decl::lowering::KeyLife::Owner,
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
    Ok(derived)
}
