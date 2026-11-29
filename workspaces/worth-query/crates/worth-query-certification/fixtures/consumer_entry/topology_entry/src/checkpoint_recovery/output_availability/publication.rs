//! Candidate publication consumes the original checked owner's decision.
use super::*;
use members::{Quantity, QuantityKey, QuantitySnapshot};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::HandlerFailure;
type Run<B> = Box<
    dyn Fn(
            &mut DecisionReader<'_, '_, '_, Schema, B>,
            &WorthQueryInvariantEntityIdentity<Schema, Body>,
        ) -> WorthQueryDecisionPlan<Snapshot, PlanarMutationDenial>
        + Send
        + Sync,
>;
macro_rules! handler {
    ($handler:ident,$binding:ident,$publish:ident,$observe:expr) => {
        pub(super) struct $handler(pub(super) Run<binding::$binding>);
        impl OperationHandler<Schema, binding::$binding> for $handler {
    fn declared_durable_capabilities() -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> { Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation]) }
            fn decide(
                &self,
                _: &binding::Input,
                _: &mut DecisionReader<'_, '_, '_, Schema, binding::$binding>,
            ) -> Result<Snapshot, HandlerFailure<PlanarMutationDenial>> {
                Err(HandlerFailure::Domain(PlanarMutationDenial::MissingCoordinate))
            }
            fn prepare_decision(
                &self,
                input: &binding::Input,
                reader: &mut DecisionReader<'_, '_, '_, Schema, binding::$binding>,
            ) -> WorthQueryDecisionPlan<Snapshot, PlanarMutationDenial> {
                if $observe {
                    let observed = (|| -> Result<(), HandlerExecutionDenial> {
                        let output = reader.resolve_entity(
                            select_field::<_, _, _, String, _, _>(super::members::AvailabilityRecords, super::members::Quantity, super::members::QuantityFacts, "QuantityKey"),
                            output_key(&input.scope_key),
                        )?;
                        reader.field(&output, select_field::<_, _, _, <QuantitySnapshot as RecordSelection>::Value, _, _>(super::members::AvailabilityRecords, super::members::Quantity, super::members::QuantityFacts, "QuantitySnapshot"))?;
                        Ok(())
                    })();
                    if let Err(error) = observed {
                        return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(
                            error,
                        ));
                    }
                }
                match reader.resolve_entity(select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), input.scope_key.clone()) {
                    Ok(root) => (self.0)(reader, &root),
                    Err(error) => {
                        WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(error))
                    }
                }
            }

            fn build_candidate(
                &self,
                input: &binding::Input,
                value: Snapshot,
                writer: &mut CandidateWriter<'_, Schema, binding::$binding>,
            ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
                match $publish(writer, &output_key(&input.scope_key), value) {
                    Ok(()) => Ok(PlanarAdjustmentResult {
                        changed_vertices: 1,
                    }),
                    Err(error) => Err(HandlerFailure::Execution(error)),
                }
            }
        }
    };
}
handler!(InitialHandler, Initial, create, false);
handler!(PreserveHandler, Preserve, preserve, true);
pub(super) fn output_key(scope: &str) -> String {
    format!("quantity:{scope}")
}
fn create(
    writer: &mut CandidateWriter<'_, Schema, binding::Initial>,
    key: &str,
    value: Snapshot,
) -> Result<(), HandlerExecutionDenial> {
    let target = writer
        .create_entity(
            Quantity::reference(),
            WorthQueryApplicationEntityKey::new(key).map_err(HandlerExecutionDenial::new)?,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &target,
            select_field::<_, _, _, String, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantityKey",
            ),
            key.to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &target,
            select_field::<_, _, _, <QuantitySnapshot as RecordSelection>::Value, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantitySnapshot",
            ),
            value,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .create_output::<binding::Created>(&target)
        .map_err(HandlerExecutionDenial::new)
}
fn preserve(
    writer: &mut CandidateWriter<'_, Schema, binding::Preserve>,
    key: &str,
    value: Snapshot,
) -> Result<(), HandlerExecutionDenial> {
    let target = writer
        .resolve_entity(
            select_field::<_, _, _, String, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantityKey",
            ),
            key.to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .write_field(
            &target,
            select_field::<_, _, _, <QuantitySnapshot as RecordSelection>::Value, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantitySnapshot",
            ),
            value,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .preserve_output::<binding::Preserved>(&target)
        .map_err(HandlerExecutionDenial::new)
}
