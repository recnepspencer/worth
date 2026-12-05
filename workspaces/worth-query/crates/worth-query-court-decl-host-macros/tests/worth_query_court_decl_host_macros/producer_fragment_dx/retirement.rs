//! Ordinary typed retire effects over a sketch and its producer output.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*, application_schema::UnitApplicationValueBinding, WorthQuery,
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

use super::{execution, schema::*, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = DiscardInput, operation = DiscardOp, binding = DiscardBinding,
    delivery = SketchDataDiscarded, result = UnitApplicationValueBinding,
    decision = Targets, outputs = Discarded, program, principal_only,
    access(
        read_entities: [Sketch, Outline];
        read_fields: [SketchRow::COL.id, OutlineRow::COL.sketch];
        read_relations: [OutlineOf];
        unlinks: [OutlineOf, ElementOf];
        deletes: [Sketch, Outline, Element];
    )
)]
pub struct Discard {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub entire_sketch: bool,
    pub extra: Option<ExtraRetirement>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum ExtraRetirement {
    UndeclaredSketch(u64),
    AuthoredSketch(u64),
    ForeignOutline(u64),
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    result = OutlineView, public = true, root = Outline, scope = OutlineRow::COL.sketch,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadOutlineByKey {
    #[worth_query(scope)]
    pub sketch: u64,
}

pub struct Discarded;
impl ApplicationMutationOutputContract<SketchSchema> for Discarded {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
        <DiscardedOutline as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
        <DiscardedSketch as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
        <AdditionalSketch as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
        <AdditionalOutline as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
    ];
}

pub struct DiscardedOutline;
impl WorthQueryApplicationOutputRole for DiscardedOutline {
    type Schema = SketchSchema;
    type Contract = Discarded;
    type Entity = Outline;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "discarded-outline";
}

pub struct DiscardedSketch;
impl WorthQueryApplicationOutputRole for DiscardedSketch {
    type Schema = SketchSchema;
    type Contract = Discarded;
    type Entity = Sketch;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryAtMostOneOutput;
    const NAME: &'static str = "discarded-sketch";
}

pub struct AdditionalSketch;
impl WorthQueryApplicationOutputRole for AdditionalSketch {
    type Schema = SketchSchema;
    type Contract = Discarded;
    type Entity = Sketch;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryAtMostOneOutput;
    const NAME: &'static str = "additional-sketch";
}

pub struct AdditionalOutline;
impl WorthQueryApplicationOutputRole for AdditionalOutline {
    type Schema = SketchSchema;
    type Contract = Discarded;
    type Entity = Outline;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryAtMostOneOutput;
    const NAME: &'static str = "additional-outline";
}

enum ExtraTarget {
    Sketch(
        WorthQueryInvariantMutationTarget<SketchSchema, Sketch>,
        bool,
    ),
    Outline(
        WorthQueryInvariantMutationTarget<SketchSchema, Outline>,
        WorthQueryInvariantMutationTarget<SketchSchema, Sketch>,
    ),
}

pub struct Targets {
    outline: WorthQueryInvariantMutationTarget<SketchSchema, Outline>,
    sketch: WorthQueryInvariantMutationTarget<SketchSchema, Sketch>,
    extra: Option<ExtraTarget>,
}

pub struct DiscardHandler;
impl OperationHandler<SketchSchema, DiscardBinding> for DiscardHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Discard,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, DiscardBinding>,
    ) -> Result<Targets, Failure> {
        let sketch = reader
            .resolve_entity(SketchRow::COL.id, input.sketch)
            .map_err(execution)?;
        let outline = reader
            .resolve_entity(OutlineRow::COL.sketch, input.sketch)
            .map_err(execution)?;
        reader
            .entity(&sketch, Sketch::reference())
            .map_err(execution)?;
        reader
            .entity(&outline, Outline::reference())
            .map_err(execution)?;
        reader
            .relations_to(OutlineOf::reference(), &sketch)
            .map_err(execution)?;
        let extra = match input.extra {
            Some(ExtraRetirement::UndeclaredSketch(id) | ExtraRetirement::AuthoredSketch(id)) => {
                let other = reader
                    .resolve_entity(SketchRow::COL.id, id)
                    .map_err(execution)?;
                reader
                    .entity(&other, Sketch::reference())
                    .map_err(execution)?;
                Some(ExtraTarget::Sketch(
                    reader.mutation_target(&other).map_err(execution)?,
                    matches!(input.extra, Some(ExtraRetirement::AuthoredSketch(_))),
                ))
            }
            Some(ExtraRetirement::ForeignOutline(id)) => {
                let other = reader
                    .resolve_entity(OutlineRow::COL.sketch, id)
                    .map_err(execution)?;
                reader
                    .entity(&other, Outline::reference())
                    .map_err(execution)?;
                let foreign = reader
                    .resolve_entity(SketchRow::COL.id, id)
                    .map_err(execution)?;
                reader
                    .relations_to(OutlineOf::reference(), &foreign)
                    .map_err(execution)?;
                Some(ExtraTarget::Outline(
                    reader.mutation_target(&other).map_err(execution)?,
                    reader.mutation_target(&foreign).map_err(execution)?,
                ))
            }
            None => None,
        };
        Ok(Targets {
            outline: reader.mutation_target(&outline).map_err(execution)?,
            sketch: reader.mutation_target(&sketch).map_err(execution)?,
            extra,
        })
    }

    fn build_candidate(
        &self,
        input: &Discard,
        targets: Targets,
        writer: &mut CandidateWriter<'_, SketchSchema, DiscardBinding>,
    ) -> Result<(), Failure> {
        let outline = writer
            .projected_entity(&targets.outline)
            .map_err(execution)?;
        let sketch = writer
            .projected_entity(&targets.sketch)
            .map_err(execution)?;
        writer
            .unlink(OutlineOf::reference(), &outline, &sketch)
            .map_err(execution)?;
        writer
            .delete_entity(Outline::reference(), &outline)
            .map_err(execution)?;
        writer
            .retire_output::<DiscardedOutline>(&outline)
            .map_err(execution)?;
        if input.entire_sketch {
            writer
                .delete_entity(Sketch::reference(), &sketch)
                .map_err(execution)?;
            writer
                .retire_output::<DiscardedSketch>(&sketch)
                .map_err(execution)?;
        }
        match targets.extra {
            Some(ExtraTarget::Sketch(other, declared)) => {
                let other = writer.projected_entity(&other).map_err(execution)?;
                writer
                    .delete_entity(Sketch::reference(), &other)
                    .map_err(execution)?;
                if declared {
                    writer
                        .retire_output::<AdditionalSketch>(&other)
                        .map_err(execution)?;
                }
            }
            Some(ExtraTarget::Outline(other, foreign)) => {
                let foreign = writer.projected_entity(&foreign).map_err(execution)?;
                let other = writer.projected_entity(&other).map_err(execution)?;
                writer
                    .unlink(OutlineOf::reference(), &other, &foreign)
                    .map_err(execution)?;
                writer
                    .delete_entity(Outline::reference(), &other)
                    .map_err(execution)?;
                writer
                    .retire_output::<AdditionalOutline>(&other)
                    .map_err(execution)?;
            }
            None => {}
        }
        Ok(())
    }
}
