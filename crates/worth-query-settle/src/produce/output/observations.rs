//! Select the suppliers and rank reach of each tracked dependency.
use super::{aspect_id, reads, Error, ProgramDecl, SettlementBindings, TableId};
use worth_query_decl::lowering::Read;
use worth_query_decl::{lowering::ClassifiedInputs, lowering::ProducerDecl};
use worth_relational::{EdgeDirection, Observed, Reach};

pub(super) struct ProducerDependencies {
    pub(super) edges: Vec<(Observed, Reach)>,
    pub(super) dynamic_index: bool,
    pub(super) authored_index: bool,
}

impl SettlementBindings {
    pub(super) fn observations(
        &self,
        program: &ProgramDecl,
        decl: &ProducerDecl,
        read: &reads::Inputs,
        inputs: &ClassifiedInputs,
    ) -> Result<ProducerDependencies, Error> {
        let name = decl.name();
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
        let observed = |i: &crate::schema::LoweredIndex| {
            read.layouts.get(&i.table())?.class_parent()?;
            i.dependency_aspect(emitted_tables.contains(&i.table()))
        };
        let dynamic_index = !read.reductions.is_empty()
            || read.indexes.values().any(|(_, i)| {
                observed(i).is_some() && (i.derived_input() || emitted_tables.contains(&i.table()))
            });
        let authored_index =
            !dynamic_index && read.indexes.values().any(|(_, i)| observed(i).is_some());

        let mut observations = Vec::new();
        for (_, aspect) in read.reductions.values() {
            observations.push((Observed::Index(*aspect), Reach::Settled));
        }
        for &input in &inputs.earlier {
            observations.push((
                Observed::Aspect(aspect_id(input, "produced", 0)),
                Reach::EarlierRanks,
            ));
        }
        for &input in &inputs.upstream {
            observations.push((
                Observed::Aspect(aspect_id(input, "produced", 0)),
                Reach::Settled,
            ));
        }
        for &input in &inputs.rows {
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
                    if let Some((standing, _, _)) =
                        layout.fields().get(field.index()).and_then(|f| f.pick())
                    {
                        observations
                            .push((Observed::Aspect(layout.aspect_of(standing)?), reach(true)));
                    }
                    let computed = layout
                        .fields()
                        .get(field.index())
                        .is_some_and(worth_query_decl::lowering::FieldDecl::is_computed);
                    observations.push((Observed::Aspect(id), reach(computed)));
                }
                for clause in &inputs.manifest {
                    if let Read::Evaluates(field) = clause
                        && field.row() == input
                    {
                        let id = layout.evaluated_formula_slot(field.index())?.aspect();
                        observations.push((Observed::Aspect(id), reach(true)));
                    }
                }
                for (_, i) in read
                    .indexes
                    .values()
                    .filter(|(_, i)| i.table() == row.table())
                {
                    if let Some(aspect) = observed(i) {
                        observations.push((Observed::Index(aspect), reach(i.derived_input())));
                    }
                }
            } else if let Some(relation) =
                program.parts().relations.iter().find(|r| r.name() == input)
            {
                // Feedback through a downstream relation is strict so a
                // same-rank reader cannot wait for its own result.
                let ranked = decl.rank().is_some();
                let own = ranked && decl.emits_relation(input);
                let feedback = ranked
                    && self.registered.values().any(|writer| {
                        writer.decl.rank().is_some()
                            && (writer.decl.inputs().upstream.contains(&name)
                                || writer.decl.footprint_source() == Some(name))
                            && writer.decl.emits_relation(input)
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
        Ok(ProducerDependencies {
            edges: observations,
            dynamic_index,
            authored_index,
        })
    }
}
