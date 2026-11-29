use super::*;
use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial, PlanarOperation};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use worth_query_decl::facade::application_schema::{
    OperationCreates, OperationLinks, OperationReads, OperationUnlinks, OperationWrites,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryCurrentOutputSelection,
    WorthQueryOperationDurableCapability,
};

/// A planar body keyed with this prefix surveys the length its commit
/// publishes before it decides.
pub(crate) const SURVEYED_BODY_KEY_PREFIX: &str = "surveyed-";

/// The widest set a survey reads before it reads that set again at exactly
/// its number: one standing body and the anchor that joins it. The alternate
/// operation declares a projection budget of 8, which pays for no wider
/// survey beside its other reads.
const SURVEY_WIDTH: usize = 2;

/// Read the bodies standing at `length`, then read them again at exactly
/// their number. A commit that gives one more body that length cannot
/// observe the second selection again, so none of its facts is rebased. A
/// commit that leaves their number alone rebases.
pub(crate) fn survey_standing_length<Schema, Binding>(
    reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    length: worth_query_consumer_values::PositiveLength,
) -> Result<(), HandlerExecutionDenial>
where
    Schema: TopologySchemaBinding,
    Binding: worth_query_decl::facade::application_operation::ApplicationMutationBinding<Schema>,
{
    let standing = reader.select_entities(
        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
            TopologyRecords,
            Body,
            Geometry,
            "Length",
        ),
        length,
        SURVEY_WIDTH,
    )?;
    reader
        .select_entities(
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
            length,
            standing.len(),
        )
        .map(drop)
}

#[cfg(test)]
pub(crate) static DECISION_ENTRIES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub struct PlanarHandler;
pub(crate) mod checkpoint_polling;
trait PlanarHandlerBinding<Schema: TopologySchemaBinding>:
    worth_query_decl::facade::application_operation::ApplicationMutationBinding<
    Schema,
    Decision = (),
    Result = PlanarAdjustmentResult,
    Denial = PlanarMutationDenial,
    Output = PlanarOutputs,
>
{
    fn planar_input(input: &Self::Input) -> &PlanarMutation;
}

impl<Schema: TopologySchemaBinding> PlanarHandlerBinding<Schema> for PlanarMutationBinding<Schema> {
    fn planar_input(input: &Self::Input) -> &PlanarMutation {
        input
    }
}
impl<Schema: TopologySchemaBinding> PlanarHandlerBinding<Schema> for PlanarEditBinding<Schema> {
    fn planar_input(input: &Self::Input) -> &PlanarMutation {
        input
    }
}
impl<Schema: TopologySchemaBinding> PlanarHandlerBinding<Schema> for EscapingPlanarBinding<Schema> {
    fn planar_input(input: &Self::Input) -> &PlanarMutation {
        &input.0
    }
}

impl<Schema: TopologySchemaBinding, Binding: PlanarHandlerBinding<Schema>>
    OperationHandler<Schema, Binding> for PlanarHandler
where
    Body: OperationReads<Binding::Operation> + OperationCreates<Binding::Operation>,
    PositionY: OperationWrites<Binding::Operation>,
    Length: OperationWrites<Binding::Operation>,

    PlanarSuccessor: OperationReads<Binding::Operation>
        + OperationLinks<Binding::Operation>
        + OperationUnlinks<Binding::Operation>,
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Binding::Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<(), HandlerFailure<PlanarMutationDenial>> {
        let input = Binding::planar_input(input);
        // This consumer deliberately leaves interruption enforcement to the owner.
        let _ = reader.checkpoint();
        #[cfg(test)]
        HANDLER_CONTACTS.with(|contacts| contacts.set(contacts.get() + 1));
        #[cfg(test)]
        DECISION_ENTRIES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Err(error) = reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            input.scope_key.clone(),
        ) {
            return Err(HandlerFailure::Execution(error));
        }
        match &input.operation {
            PlanarOperation::CreateCycle(vertices) => {
                if vertices.is_empty() {
                    return Err(HandlerFailure::Domain(PlanarMutationDenial::EmptyCycle));
                }
            }
            PlanarOperation::Adjust(adjustments) => {
                for adjustment in adjustments {
                    let entity = match reader.resolve_entity(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        adjustment.body_key.clone(),
                    ) {
                        Ok(entity) => entity,
                        Err(error) => return Err(HandlerFailure::Execution(error)),
                    };
                    match reader.field(
                        &entity,
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                    ) {
                        Ok(Some(_)) => {}
                        Ok(None) => {
                            return Err(HandlerFailure::Domain(
                                PlanarMutationDenial::MissingCoordinate,
                            ))
                        }
                        Err(error) => return Err(HandlerFailure::Execution(error)),
                    }
                }
            }
            PlanarOperation::PublishDerivedOutput(output) => {
                // These fixture keys exercise actual context consumption for
                // the opted-in initial producer. The ordinary key keeps the
                // tracked projection-only decision path.
                if output.body_key == "anchor-isolated" {
                    let _ = reader.reader().version();
                } else if output.body_key == "anchor-island" {
                    let _ = reader.key_identity();
                } else if output.body_key.starts_with(SURVEYED_BODY_KEY_PREFIX)
                    && let Err(error) = survey_standing_length(reader, output.value)
                {
                    return Err(HandlerFailure::Execution(error));
                }
                let entity = match reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    output.body_key.clone(),
                ) {
                    Ok(entity) => entity,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                match reader.field(
                    &entity,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                ) {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        return Err(HandlerFailure::Domain(
                            PlanarMutationDenial::MissingCoordinate,
                        ))
                    }
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                }
            }
            PlanarOperation::RetargetSuccessor {
                source_key,
                previous_target_key,
                replacement_target_key,
            } => {
                let source = match reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    source_key.clone(),
                ) {
                    Ok(entity) => entity,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                let previous = match reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    previous_target_key.clone(),
                ) {
                    Ok(entity) => entity,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                if let Err(error) = reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    replacement_target_key.clone(),
                ) {
                    return Err(HandlerFailure::Execution(error));
                }
                match reader.related_one(PlanarSuccessor::reference(), &source) {
                    Ok(target) if target == previous => {}
                    Ok(_) => {
                        return Err(HandlerFailure::Domain(
                            PlanarMutationDenial::UnexpectedSuccessor,
                        ))
                    }
                    Err(error) => {
                        return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                            error,
                        )))
                    }
                }
                match reader.related_one_incoming(PlanarSuccessor::reference(), &previous) {
                    Ok(incoming) if incoming == source => {}
                    Ok(_) => {
                        return Err(HandlerFailure::Domain(
                            PlanarMutationDenial::UnexpectedSuccessor,
                        ))
                    }
                    Err(error) => {
                        return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                            error,
                        )))
                    }
                }
            }
            PlanarOperation::VerifyCurrentOutputs(expectations)
            | PlanarOperation::VerifyFinalCurrentOutputs(expectations) => {
                for expectation in expectations {
                    let producer = match reader.resolve_entity(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        expectation.producer_key.clone(),
                    ) {
                        Ok(entity) => entity,
                        Err(error) => return Err(HandlerFailure::Execution(error)),
                    };
                    let selected = match &input.operation {
                        PlanarOperation::VerifyFinalCurrentOutputs(_) => {
                            reader.current_output::<PlanarFinalOutputFamily, Body>(&producer)
                        }
                        _ => reader.current_output::<PlanarOutputFamily, Body>(&producer),
                    };
                    let output = match selected {
                        Ok(WorthQueryCurrentOutputSelection::Unique(output)) => output,
                        Ok(WorthQueryCurrentOutputSelection::Missing) => {
                            return Err(HandlerFailure::Domain(
                                PlanarMutationDenial::CurrentOutputMissing,
                            ))
                        }
                        Ok(WorthQueryCurrentOutputSelection::Ambiguous(_)) => {
                            return Err(HandlerFailure::Domain(
                                PlanarMutationDenial::CurrentOutputAmbiguous,
                            ))
                        }
                        Ok(WorthQueryCurrentOutputSelection::ObsoleteSource) => {
                            return Err(HandlerFailure::Domain(
                                PlanarMutationDenial::CurrentOutputObsolete,
                            ))
                        }
                        Err(error) => return Err(HandlerFailure::Execution(error)),
                    };
                    match reader.field(
                        &output,
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                    ) {
                        Ok(Some(key)) if key == expectation.output_key => {}
                        Ok(_) => {
                            return Err(HandlerFailure::Domain(
                                PlanarMutationDenial::UnexpectedCurrentOutput,
                            ))
                        }
                        Err(error) => return Err(HandlerFailure::Execution(error)),
                    }
                }
            }
        }
        checkpoint_polling::poll(reader);
        Ok(())
    }

    fn build_candidate(
        &self,
        input: &Binding::Input,
        _: (),
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        #[cfg(test)]
        checkpoint_polling::candidate_started();
        match author(Binding::planar_input(input), writer) {
            Ok(changed_vertices) => Ok(PlanarAdjustmentResult { changed_vertices }),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}
mod candidate;
use candidate::author;

#[cfg(test)]
thread_local! { static HANDLER_CONTACTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[cfg(test)]
pub(crate) fn handler_contacts() -> usize {
    HANDLER_CONTACTS.with(std::cell::Cell::get)
}
