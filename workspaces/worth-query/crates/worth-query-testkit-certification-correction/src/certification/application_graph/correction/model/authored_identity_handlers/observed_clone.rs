//! The snapshot payload is read from the same parent later edited by the court.
use super::super::observed_clone::{Binding, CloneNumber, Snapshot};
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &CloneNumber,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<Snapshot, HandlerFailure<MissingValue>> {
        let parent = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(parent) => parent,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        macro_rules! read {
            ($Field:ty) => {
                match reader.field(&parent, <$Field>::at(stringify!($Field))) {
                    Ok(Some(value)) => value,
                    Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(cause) => return Err(HandlerFailure::Execution(cause)),
                }
            };
        }
        let key = read!(Key);
        if key != input.key || input.name == key {
            return Err(HandlerFailure::Domain(MissingValue));
        }
        let image = Restore {
            key,
            name: input.name.clone(),
            primary: read!(Primary).0,
            secondary: read!(Secondary),
            read_enabled: read!(ReadEnabled),
            ceiling: read!(Ceiling),
            calculated: read!(Calculated),
            collateral: None,
        };
        if let Err(cause) = reader.entity(&parent, Number::reference()) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&parent) {
            Ok(parent) => Ok(Snapshot { parent, image }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &CloneNumber,
        Snapshot { parent, image }: Snapshot,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let result = (|| {
            creation!(@image writer, parent, image);
            Ok::<(), HandlerExecutionDenial>(())
        })();
        match result {
            Ok(()) => Ok(Edited),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
