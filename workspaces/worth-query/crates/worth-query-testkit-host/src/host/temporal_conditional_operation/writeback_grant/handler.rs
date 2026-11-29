//! The grant-backed writeback operation reads and updates the temporal intent.

use super::*;

impl OperationHandler<TemporalHostSchema, SummaryBinding> for SummaryHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &WriteSummary,
        reader: &mut DecisionReader<'_, '_, '_, TemporalHostSchema, SummaryBinding>,
    ) -> Result<SummaryTarget, HandlerFailure<SummaryDenial>> {
        let mut decide = || -> Result<_, HandlerExecutionDenial> {
            if input.revoke {
                let grant = reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        WritebackGrant,
                        GrantFacts,
                        "GrantIdentity",
                    ),
                    GRANT.to_owned(),
                )?;
                if reader
                    .field(
                        &grant,
                        select_field::<_, _, _, String, _, _>(
                            TemporalModel,
                            WritebackGrant,
                            GrantFacts,
                            "GrantStatus",
                        ),
                    )?
                    .as_deref()
                    != Some(ACTIVE)
                {
                    return Ok(None);
                }
                return reader
                    .mutation_target(&grant)
                    .map(SummaryTarget::Grant)
                    .map(Some);
            }
            let entity = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentIdentityField",
                ),
                input.intent.clone(),
            )?;
            let same_summary = reader
                .field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                )?
                .as_ref()
                == Some(&input.text);
            if input.gate.is_some() {
                let _ = reader.field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentGateField",
                    ),
                )?;
            }
            if input.shared_gate.is_some() {
                let _ = reader.field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentSharedGateField",
                    ),
                )?;
            }
            if input.rearm_at_revision.is_some() {
                let _ = reader.field(
                    &entity,
                    select_field::<_, _, _, u64, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentRevisionField",
                    ),
                )?;
                let _ = reader.field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentLifecycleField",
                    ),
                )?;
            }
            if same_summary
                && input.gate.is_none()
                && input.shared_gate.is_none()
                && input.rearm_at_revision.is_none()
            {
                return Ok(None);
            }
            reader
                .mutation_target(&entity)
                .map(SummaryTarget::Intent)
                .map(Some)
        };
        match decide() {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(SummaryDenial::Unchanged)),
            Err(denial) => Err(HandlerFailure::Execution(denial)),
        }
    }

    fn build_candidate(
        &self,
        input: &WriteSummary,
        decision: SummaryTarget,
        writer: &mut CandidateWriter<'_, TemporalHostSchema, SummaryBinding>,
    ) -> Result<SummaryWritten, HandlerFailure<SummaryDenial>> {
        let result = match decision {
            SummaryTarget::Intent(target) => writer.projected_entity(&target).and_then(|entity| {
                writer.write_field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::facade::host::schema::TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                    input.text.clone(),
                )?;
                if let Some(gate) = &input.gate {
                    writer.write_field(
                        &entity,
                        select_field::<_, _, _, String, _, _>(
                            crate::facade::host::schema::TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentGateField",
                        ),
                        gate.clone(),
                    )?;
                }
                if let Some(gate) = &input.shared_gate {
                    writer.write_field(
                        &entity,
                        select_field::<_, _, _, String, _, _>(
                            crate::facade::host::schema::TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentSharedGateField",
                        ),
                        gate.clone(),
                    )?;
                }
                if let Some(revision) = input.rearm_at_revision {
                    writer.write_field(
                        &entity,
                        select_field::<_, _, _, u64, _, _>(
                            crate::facade::host::schema::TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentRevisionField",
                        ),
                        revision,
                    )?;
                    writer.write_field(
                        &entity,
                        select_field::<_, _, _, String, _, _>(
                            crate::facade::host::schema::TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentLifecycleField",
                        ),
                        "active".to_owned(),
                    )?;
                }
                Ok(())
            }),
            SummaryTarget::Grant(target) => writer.projected_entity(&target).and_then(|entity| {
                writer.write_field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        WritebackGrant,
                        GrantFacts,
                        "GrantStatus",
                    ),
                    "revoked".to_owned(),
                )
            }),
        };
        match result {
            Ok(()) => Ok(SummaryWritten),
            Err(denial) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            ))),
        }
    }
}
