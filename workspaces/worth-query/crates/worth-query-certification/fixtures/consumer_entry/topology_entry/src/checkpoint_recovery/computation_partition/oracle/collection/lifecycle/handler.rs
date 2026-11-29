//! Both lifecycle handlers borrow the same installed checked computation.
use super::binding::{CreatedSupport, CreatedTotal, PreservedSupport, PreservedTotal};
use super::*;
use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial, PositiveLength};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::HandlerFailure;
use worth_query_host::facade::primary_graph::WorthQueryInvariantEntityIdentity;

type Run<Schema, Binding> = Box<
    dyn Fn(
            &mut DecisionReader<'_, '_, '_, Schema, Binding>,
            &WorthQueryInvariantEntityIdentity<Schema, facts::EntrySet>,
        ) -> WorthQueryDecisionPlan<Option<u64>, PlanarMutationDenial>
        + Send
        + Sync,
>;

macro_rules! handler {
    ($handler:ident, $binding:ident, $publish:ident, $observe:ident) => {
        pub(super) struct $handler<Schema: TopologySchemaBinding>(
            Option<Run<Schema, $binding<Schema>>>,
        );
        impl<Schema: TopologySchemaBinding> $handler<Schema> {
            pub(super) fn idle() -> Self {
                Self(None)
            }
            pub(super) fn running(
                run: impl Fn(
                        &mut DecisionReader<'_, '_, '_, Schema, $binding<Schema>>,
                        &WorthQueryInvariantEntityIdentity<Schema, facts::EntrySet>,
                    ) -> WorthQueryDecisionPlan<Option<u64>, PlanarMutationDenial>
                    + Send
                    + Sync
                    + 'static,
            ) -> Self {
                Self(Some(Box::new(run)))
            }
        }
        impl<Schema: TopologySchemaBinding> OperationHandler<Schema, $binding<Schema>>
            for $handler<Schema>
        {
    fn declared_durable_capabilities() -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> { Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation]) }
            fn decide(
                &self,
                _: &RegionOutputInput,
                _: &mut DecisionReader<'_, '_, '_, Schema, $binding<Schema>>,
            ) -> Result<(u64, bool, u64), HandlerFailure<PlanarMutationDenial>> {
                Err(HandlerFailure::Domain(PlanarMutationDenial::MissingCoordinate))
            }
            fn prepare_decision(
                &self,
                input: &RegionOutputInput,
                reader: &mut DecisionReader<'_, '_, '_, Schema, $binding<Schema>>,
            ) -> WorthQueryDecisionPlan<(u64, bool, u64), PlanarMutationDenial> {
                let Some(run) = &self.0 else {
                    return WorthQueryDecisionPlan::immediate(HandlerResult::DomainDenied(
                        PlanarMutationDenial::MissingCoordinate,
                    ));
                };
                let present = match $observe(input, reader) {
                    Ok(present) => present,
                    Err(error) => {
                        return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(
                            error,
                        ))
                    }
                };
                let command = *reader.idempotency_key();
                let set = match reader
                    .resolve_entity(facts::EntrySetKey::at("EntrySetKey"), input.entries.clone())
                {
                    Ok(set) => set,
                    Err(error) => {
                        return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(
                            error,
                        ))
                    }
                };
                run(reader, &set).and_then(move |value| match value {
                    Some(bits) => HandlerResult::Completed((bits, present, command)),
                    None => HandlerResult::DomainDenied(PlanarMutationDenial::MissingCoordinate),
                })
            }

            fn build_candidate(
                &self,
                input: &RegionOutputInput,
                (bits, present, command): (u64, bool, u64),
                writer: &mut CandidateWriter<'_, Schema, $binding<Schema>>,
            ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
                let value = f64::from_bits(bits);
                // This fixture stores integer totals in the existing PositiveLength field.
                if !value.is_finite()
                    || value.fract() != 0.0
                    || !(1.0..=(1_u64 << 53) as f64).contains(&value)
                {
                    return Err(HandlerFailure::Domain(PlanarMutationDenial::MissingCoordinate));
                }
                let value =
                    PositiveLength::new(value as u64).expect("checked positive integer total");
                match $publish(
                    writer,
                    &output_key(&input.scope_key),
                    value,
                    present,
                    command,
                ) {
                    Ok(()) => Ok(PlanarAdjustmentResult {
                        changed_vertices: 1,
                    }),
                    Err(error) => Err(HandlerFailure::Execution(error)),
                }
            }
        }
    };
}
handler!(
    InitialHandler,
    InitialBinding,
    create,
    observe_initial_topology
);
handler!(
    PreserveHandler,
    PreserveBinding,
    preserve,
    observe_preserved_topology
);

fn observe_preserved_topology<Schema: TopologySchemaBinding>(
    input: &RegionOutputInput,
    reader: &mut DecisionReader<'_, '_, '_, Schema, PreserveBinding<Schema>>,
) -> Result<bool, HandlerExecutionDenial> {
    let key = output_key(&input.scope_key);
    for member_key in [key.clone(), format!("{key}:b"), format!("{key}:c")] {
        // Selection alone grants nothing: the real decision reader resolves
        // and records each native target for the subsequent candidate writer.
        let body = reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            member_key,
        )?;
        // Replacement lowering needs the actual field preimage, in addition
        // to the observed entity. The total still comes only from the collection.
        reader.field(
            &body,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )?;
    }
    members::observe(input, reader)
}

fn observe_initial_topology<Schema: TopologySchemaBinding>(
    _: &RegionOutputInput,
    _: &mut DecisionReader<'_, '_, '_, Schema, InitialBinding<Schema>>,
) -> Result<bool, HandlerExecutionDenial> {
    Ok(false)
}

fn create<Schema: TopologySchemaBinding>(
    writer: &mut CandidateWriter<'_, Schema, InitialBinding<Schema>>,
    key: &str,
    value: PositiveLength,
    _: bool,
    command: u64,
) -> Result<(), HandlerExecutionDenial> {
    let mut bodies = Vec::new();
    for (suffix, x, y) in [("", 1, 1), ("b", 2, 1), ("c", 1, 2)] {
        let member_key = if suffix.is_empty() {
            key.to_owned()
        } else {
            format!("{key}:{suffix}")
        };
        let body = writer
            .create_entity(
                Body::reference(),
                primary_graph::WorthQueryApplicationEntityKey::new(member_key.clone())
                    .map_err(HandlerExecutionDenial::new)?,
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &body,
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                member_key,
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &body,
                select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionX",
                ),
                length(x),
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &body,
                select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionY",
                ),
                length(y),
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &body,
                select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    Geometry,
                    "Length",
                ),
                value,
            )
            .map_err(HandlerExecutionDenial::new)?;
        if suffix.is_empty() {
            writer
                .create_output::<CreatedTotal<Schema>>(&body)
                .map_err(HandlerExecutionDenial::new)?;
        } else {
            writer
                .create_member::<CreatedSupport<Schema>>(suffix, &body)
                .map_err(HandlerExecutionDenial::new)?;
        }
        bodies.push(body);
    }
    for index in 0..3 {
        writer
            .link(
                PlanarSuccessor::reference(),
                format!("{key}:successor:{index}"),
                &bodies[index],
                &bodies[(index + 1) % 3],
            )
            .map_err(HandlerExecutionDenial::new)?;
    }
    if members::required(PositiveLength::get(&value)) {
        members::create_initial(
            writer,
            &bodies[0],
            key,
            PositiveLength::get(&value),
            command,
        )?;
    }
    Ok(())
}

fn preserve<Schema: TopologySchemaBinding>(
    writer: &mut CandidateWriter<'_, Schema, PreserveBinding<Schema>>,
    key: &str,
    value: PositiveLength,
    present: bool,
    command: u64,
) -> Result<(), HandlerExecutionDenial> {
    for suffix in ["", "b", "c"] {
        let member_key = if suffix.is_empty() {
            key.to_owned()
        } else {
            format!("{key}:{suffix}")
        };
        let body = writer
            .resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                member_key,
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .write_field(
                &body,
                select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    Geometry,
                    "Length",
                ),
                value,
            )
            .map_err(HandlerExecutionDenial::new)?;
        if suffix.is_empty() {
            writer
                .preserve_output::<PreservedTotal<Schema>>(&body)
                .map_err(HandlerExecutionDenial::new)?;
        } else {
            writer
                .preserve_member::<PreservedSupport<Schema>>(suffix, &body)
                .map_err(HandlerExecutionDenial::new)?;
        }
    }
    members::preserve(writer, key, PositiveLength::get(&value), present, command)
}
