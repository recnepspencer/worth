use super::*;

impl ProducerRegistry {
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
            shared: self.shared_inputs(decl.shared())?,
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
                        .is_some_and(worth_query_decl::lowering::FieldDecl::is_computed);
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
        let (table, group) = group_inputs(registration, program, layouts)?;
        if let Some((_, inputs)) = &group {
            derived = derived.observes(Observed::Aspect(inputs.key), Reach::Settled);
        }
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
