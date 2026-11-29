//! Real operation handlers author the source; Native owns the derived restore.
use super::{co_roles::*, lifecycle::*, *};
use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub struct Handler;
mod creation;
mod restoration;
impl<S: Scenario> OperationHandler<S, RetireBinding<S>> for Handler {
    fn decide(
        &self,
        input: &Retire,
        reader: &mut DecisionReader<'_, '_, '_, S, RetireBinding<S>>,
    ) -> Result<RetirementTargets<S>, HandlerFailure<()>> {
        let result = (|| {
            let mut targets = Vec::new();
            let mut edges = Vec::new();
            let mut stage_edges = Vec::new();
            let mut stage_relinks = Vec::new();
            for (index, id) in std::iter::once(&input.id)
                .chain(&input.co_anchors)
                .chain(&input.descendants)
                .enumerate()
            {
                let entity = reader.resolve_entity(schema::id::<S>(), *id)?;
                reader.entity(&entity, schema::node::<S>())?;
                // The authored inverse demands only its distinguished source's
                // pre-image. Native owns all derived publication payloads.
                if index <= input.co_anchors.len() {
                    reader.field(&entity, schema::id::<S>())?;
                    reader.field(&entity, schema::value::<S>())?;
                }
                if matches!(S::MODE, 5 | 13 | 19 | 20 | 72) {
                    for edge in reader
                        .relations_to(Peer::reference(), &entity)
                        .map_err(HandlerExecutionDenial::new)?
                    {
                        if matches!(S::MODE, 19 | 20 | 72) {
                            let from = reader
                                .field(edge.from(), schema::id::<S>())?
                                .expect("business peer has its logical key");
                            if !input.descendants.contains(&from) {
                                continue;
                            }
                        }
                        edges.push((
                            reader.mutation_target(edge.from())?,
                            reader.mutation_target(&entity)?,
                        ));
                    }
                }
                if S::MODE == 43 && input.descendants.contains(id) {
                    for edge in reader
                        .relations_from(Peer::reference(), &entity)
                        .map_err(HandlerExecutionDenial::new)?
                    {
                        edges.push((
                            reader.mutation_target(edge.from())?,
                            reader.mutation_target(edge.to())?,
                        ));
                    }
                }
                if matches!(S::MODE, 30 | 39 | 40 | 41) {
                    relation_splice::read_retirement(
                        reader,
                        &entity,
                        &mut stage_edges,
                        &mut stage_relinks,
                        input.relation_fault,
                    )?;
                }
                if matches!(S::MODE, 21 | 60) {
                    for edge in reader
                        .relations_from(PreviousStage::reference(), &entity)
                        .map_err(HandlerExecutionDenial::new)?
                    {
                        stage_edges.push((
                            reader.mutation_target(edge.from())?,
                            reader.mutation_target(edge.to())?,
                        ));
                    }
                }
                targets.push(reader.mutation_target(&entity)?);
            }
            let body = if <S::Heterogeneous as heterogeneous::Profile>::RETIRES_BODY {
                let body = reader.resolve_entity(
                    select_field::<OwnershipModel, _, _, u64, _, _>(
                        OwnershipModel,
                        heterogeneous::Body,
                        heterogeneous::BodyIdentity,
                        "BodyKey",
                    ),
                    10000 + input.id,
                )?;
                reader.entity(&body, heterogeneous::Body::reference())?;
                reader.field(
                    &body,
                    select_field::<OwnershipModel, _, _, u64, _, _>(
                        OwnershipModel,
                        heterogeneous::Body,
                        heterogeneous::BodyIdentity,
                        "BodyKey",
                    ),
                )?;
                Some(reader.mutation_target(&body)?)
            } else {
                None
            };
            let wire = <S::Boundary as sheet_boundary::Profile>::read_retirement(reader, input.id)?;
            Ok(RetirementTargets {
                wire,
                body,
                nodes: targets,
                edges,
                stage_edges,
                stage_relinks,
            })
        })();
        match result {
            Ok(targets) => Ok(targets),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Retire,
        targets: RetirementTargets<S>,
        writer: &mut CandidateWriter<'_, S, RetireBinding<S>>,
    ) -> Result<(), HandlerFailure<()>> {
        let result: Result<(), WorthQueryApplicationAttemptDenial> = (|| {
            <S::Heterogeneous as heterogeneous::Profile>::retire(targets.body, writer)?;
            <S::Boundary as sheet_boundary::Profile>::retire_created(writer, targets.wire)?;
            for (from, to) in targets.stage_edges {
                let from = writer.projected_entity(&from)?;
                let to = writer.projected_entity(&to)?;
                writer.unlink(PreviousStage::reference(), &from, &to)?;
            }
            for (index, (from, to)) in targets.stage_relinks.into_iter().enumerate() {
                let from = writer.projected_entity(&from)?;
                let to = writer.projected_entity(&to)?;
                writer.link(
                    PreviousStage::reference(),
                    &format!("splice-{index}"),
                    &from,
                    &to,
                )?;
            }
            for (from, to) in targets.edges {
                let from = writer.projected_entity(&from)?;
                let to = writer.projected_entity(&to)?;
                writer.unlink(Peer::reference(), &from, &to)?;
            }
            for (index, target) in targets.nodes.into_iter().enumerate() {
                let entity = writer.projected_entity(&target)?;
                writer.delete_entity(schema::node::<S>(), &entity)?;
                if index > 0 && index <= input.co_anchors.len() {
                    match index {
                        1 => writer.retire_output::<CoRetired<S, 0>>(&entity)?,
                        2 => writer.retire_output::<CoRetired<S, 1>>(&entity)?,
                        _ => unreachable!(),
                    }
                    continue;
                }
                match index.saturating_sub(input.co_anchors.len()) {
                    0 => writer.retire_output::<Retired<S>>(&entity)?,
                    1 => writer.retire_output::<Descendant<S, 0>>(&entity)?,
                    2 => writer.retire_output::<Descendant<S, 1>>(&entity)?,
                    3 => writer.retire_output::<Descendant<S, 2>>(&entity)?,
                    4 => writer.retire_output::<Descendant<S, 3>>(&entity)?,
                    5 => writer.retire_output::<Descendant<S, 4>>(&entity)?,
                    6 => writer.retire_output::<Descendant<S, 5>>(&entity)?,
                    _ => unreachable!("fixed roster has at most seven rows"),
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
impl<S: Scenario> OperationHandler<S, PlainBinding<S>> for Handler {
    fn decide(
        &self,
        input: &Plain,
        reader: &mut DecisionReader<'_, '_, '_, S, PlainBinding<S>>,
    ) -> Result<Vec<Target<S>>, HandlerFailure<()>> {
        let result = (|| {
            let mut targets = Vec::new();
            for (index, id) in std::iter::once(&input.id)
                .chain(&input.descendants)
                .enumerate()
            {
                let entity = reader.resolve_entity(schema::id::<S>(), *id)?;
                reader.entity(&entity, schema::node::<S>())?;
                // The authored inverse demands only its distinguished source's
                // pre-image. Native owns all derived publication payloads.
                if index == 0 {
                    reader.field(&entity, schema::id::<S>())?;
                    reader.field(&entity, schema::value::<S>())?;
                }
                targets.push(reader.mutation_target(&entity)?);
            }
            Ok(targets)
        })();
        match result {
            Ok(targets) => Ok(targets),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Plain,
        targets: Vec<Target<S>>,
        writer: &mut CandidateWriter<'_, S, PlainBinding<S>>,
    ) -> Result<(), HandlerFailure<()>> {
        let result: Result<(), WorthQueryApplicationAttemptDenial> = (|| {
            for (index, target) in targets.into_iter().enumerate() {
                let entity = writer.projected_entity(&target)?;
                if index == 0 && input.replacement {
                    let created = writer.create_entity_in_context(
                        &entity,
                        schema::node::<S>(),
                        WorthQueryApplicationEntityKey::new("mixed-replacement").unwrap(),
                    )?;
                    writer.initialize_field(&created, schema::id::<S>(), 999)?;
                    writer.initialize_field(&created, schema::value::<S>(), 0)?;
                    writer.create_output::<Extra<S>>(&created)?;
                }
                writer.delete_entity(schema::node::<S>(), &entity)?;
                match index {
                    0 => writer.retire_output::<Retired<S>>(&entity)?,
                    1 => writer.retire_output::<Descendant<S, 0>>(&entity)?,
                    2 => writer.retire_output::<Descendant<S, 1>>(&entity)?,
                    3 => writer.retire_output::<Descendant<S, 2>>(&entity)?,
                    4 => writer.retire_output::<Descendant<S, 3>>(&entity)?,
                    5 => writer.retire_output::<Descendant<S, 4>>(&entity)?,
                    6 => writer.retire_output::<Descendant<S, 5>>(&entity)?,
                    _ => unreachable!("fixed roster has at most seven rows"),
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
