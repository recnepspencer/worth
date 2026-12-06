//! Admission, idempotency resolution, and settlement of a keyed edit envelope.
use super::AuthoredEnvelopeResolution as Resolution;
use super::*;

impl<S, Stages: EditStageList<S>, Key> WorthQueryKeyedEditEnvelope<'_, S, Stages, Key>
where
    S: ApplicationSchema,
{
    pub fn execute_performed<Program>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, Program>,
        execution: worth_query_execution::facade::ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Program: ApplicationProgramDefinition<S>,
        Stages: entry::CaptureEditStages<S, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.advance(
            program,
            execution,
            AuthoredEnvelopeResolutionPurpose::Execute,
        )
    }

    /// Executes under the session's original caller-funded completion phase.
    pub fn execute_performed_in_advancement<Program>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, Program>,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Program: ApplicationProgramDefinition<S>,
        Stages: entry::CaptureEditStages<S, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.advance_in_phase(program, phase, AuthoredEnvelopeResolutionPurpose::Execute)
    }

    /// Reads the original aggregate key without planning or executing any stage.
    pub fn resolve_idempotency<Program>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, Program>,
        execution: worth_query_execution::facade::ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Program: ApplicationProgramDefinition<S>,
        Stages: entry::CaptureEditStages<S, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.advance(
            program,
            execution,
            AuthoredEnvelopeResolutionPurpose::ResolveOnly,
        )
    }

    pub(super) fn advance<Program>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, Program>,
        execution: worth_query_execution::facade::ExecutionRequest<'_, '_>,
        purpose: AuthoredEnvelopeResolutionPurpose,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Program: ApplicationProgramDefinition<S>,
        Stages: entry::CaptureEditStages<S, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        let envelope_failure = |cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
        };
        let context = &self.envelope.context;
        let application = context.application;
        let scope = context.scope;
        let advanced = application.with_application_execution_request(
            execution,
            scope,
            purpose == AuthoredEnvelopeResolutionPurpose::Execute,
            |phase| self.advance_in_phase(program, &phase, purpose),
        );
        advanced.map_err(envelope_failure)?
    }

    pub(super) fn advance_in_phase<Program>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, Program>,
        phase: &WorthQueryAdvancementPhase<'_>,
        purpose: AuthoredEnvelopeResolutionPurpose,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Program: ApplicationProgramDefinition<S>,
        Stages: entry::CaptureEditStages<S, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        let envelope_failure = |cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
        };
        let context = &self.envelope.context;
        let application = context.application;
        let checked = phase
            .checked_execution_request_for(application.product_runtime())
            .map_err(|cause| {
                WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
            })?;
        checked.consult().map_err(|cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
        })?;
        let key = Arc::new(
            ApplicationEditEnvelopeKey::encode(Program::IDENTITY.as_str(), self.key).map_err(
                |cause| {
                    WorthQueryEditEnvelopeExecutionDenial::envelope(
                        Program::IDENTITY.as_str(),
                        WorthQueryApplicationRequestMutationDenial::Identity(
                            ApplicationMutationIdentityDenial::Key(cause),
                        ),
                    )
                },
            )?,
        );
        let stage_count = self.envelope.stages.len();
        if stage_count == 0 {
            return Ok(WorthQueryEditEnvelopeOutcome::Empty);
        }
        let mut entries = Vec::with_capacity(stage_count);
        self.envelope.stages.entries(&mut entries);
        let intents = entries
            .iter()
            .enumerate()
            .map(|(ordinal, entry)| {
                entry
                    .intent(context, phase, &key, ordinal)
                    .map_err(|cause| {
                        WorthQueryEditEnvelopeExecutionDenial::stage(
                            ordinal,
                            entry.binding(),
                            cause,
                        )
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let intent = key.intent(context.order, &intents).map_err(|cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(
                Program::IDENTITY.as_str(),
                WorthQueryApplicationRequestMutationDenial::Identity(
                    ApplicationMutationIdentityDenial::Input(cause),
                ),
            )
        })?;
        let capture = || {
            let mut captured = Vec::new();
            for (ordinal, entry) in entries.iter().enumerate() {
                captured.push(entry.secondary(context, program, phase, &key, ordinal)?);
            }
            if let Some(discovery) = self.envelope.stages.discovery(&key) {
                if stage_count != 1
                    || !matches!(context.order, ApplicationEditEnvelopeOrder::OrderedAuthored)
                {
                    return Err(WorthQueryEditEnvelopeExecutionDenial::envelope(
                        Program::IDENTITY.as_str(),
                        WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired,
                    ));
                }
                let prefix = captured.pop().expect("one authored prefix");
                captured.push(prefix.with_discovery(
                    &worth_query_execution::publication_boundary::program_publication_access(),
                    discovery,
                ));
            }
            Ok(captured)
        };
        let expected_head = self.expected_head;
        let continue_after_resolution = |mut captured: Vec<_>, resolution: Resolution<'_>| {
            let unseen = match resolution {
                Resolution::Recorded(resolution) => {
                    return super::replay::recorded(resolution).map_err(envelope_failure);
                }
                Resolution::Refused(cause) => {
                    return Ok(WorthQueryEditEnvelopeOutcome::Uncommitted(
                        WorthQueryApplicationUncommitted::Denied(cause),
                    ));
                }
                Resolution::AdmissionBasisChanged(stage) => {
                    return Ok(WorthQueryEditEnvelopeOutcome::AdmissionBasisChanged(stage));
                }
                Resolution::Unseen(unseen) => unseen,
            };
            if purpose == AuthoredEnvelopeResolutionPurpose::ResolveOnly {
                return Ok(WorthQueryEditEnvelopeOutcome::Unseen);
            }
            let order =
                worth_query_execution::publication_boundary::authored_edit::order_authored_stages(
                    &checked,
                    &mut captured,
                    phase,
                    context.application,
                    &unseen,
                );
            if order.is_err()
                && let Some((ordinal, entry, cause)) =
                    entries.iter().enumerate().find_map(|(ordinal, entry)| {
                        entry
                            .take_admission_denial()
                            .map(|cause| (ordinal, entry, cause))
                    })
            {
                return Err(WorthQueryEditEnvelopeExecutionDenial::stage(
                    ordinal,
                    entry.binding(),
                    cause,
                ));
            }
            let order = match order {
                Ok(order) => order,
                Err(DeclaredEditOrderRefusal::Planning(cause)) => {
                    return Err(WorthQueryEditEnvelopeExecutionDenial::envelope(
                        Program::IDENTITY.as_str(),
                        cause,
                    ))
                }
                Err(DeclaredEditOrderRefusal::Execution(cause)) => {
                    return Err(WorthQueryEditEnvelopeExecutionDenial::envelope(
                        Program::IDENTITY.as_str(),
                        cause,
                    ))
                }
                Err(DeclaredEditOrderRefusal::Cycle(cycle)) => {
                    return Ok(WorthQueryEditEnvelopeOutcome::CyclicStages(cycle))
                }
                Err(DeclaredEditOrderRefusal::StageAfterProducer(dependency)) => {
                    return Ok(WorthQueryEditEnvelopeOutcome::StageAfterProducer(
                        dependency,
                    ))
                }
            };
            let Some(&prefix) = order.first() else {
                return Ok(WorthQueryEditEnvelopeOutcome::Empty);
            };
            let secondary = order
                .iter()
                .map(|ordinal| captured[*ordinal].clone())
                .collect();
            let brand = self.envelope.brand.clone();
            let outcome = entries[prefix].execute_prefix(
                context,
                program,
                phase,
                &key,
                prefix,
                &unseen,
                intent,
                secondary,
                brand.clone(),
            )?;
            match outcome {
                WorthQueryEditEnvelopeOutcome::Committed(mut receipt) => {
                    for entry in &entries {
                        entry.retain_commit();
                    }
                    receipt.stage_count = receipt.stage_count.max(stage_count);
                    Ok(WorthQueryEditEnvelopeOutcome::Committed(receipt))
                }
                WorthQueryEditEnvelopeOutcome::Uncommitted(
                    WorthQueryApplicationUncommitted::ProductStale(_),
                ) if expected_head.is_some() => Ok(WorthQueryEditEnvelopeOutcome::Uncommitted(
                    WorthQueryApplicationUncommitted::Denied(
                        WorthQueryApplicationCommitDenial::expected_head_moved(),
                    ),
                )),
                WorthQueryEditEnvelopeOutcome::Uncommitted(mut outcome) => {
                    for (ordinal, entry) in entries.iter().enumerate() {
                        if let Some(cause) = entry.take_admission_denial() {
                            return Err(WorthQueryEditEnvelopeExecutionDenial::stage(
                                ordinal,
                                entry.binding(),
                                cause,
                            )
                            .with_uncommitted(outcome));
                        }
                        match entry.take_failure(&brand, outcome) {
                            Ok(refused) => return Ok(refused),
                            Err(retained) => outcome = retained,
                        }
                    }
                    Ok(WorthQueryEditEnvelopeOutcome::Uncommitted(outcome))
                }
                other => Ok(other),
            }
        };
        with_resolved_edit_envelope(
            &worth_query_execution::publication_boundary::program_publication_access(),
            phase,
            application,
            context.branch,
            intent,
            purpose,
            expected_head,
            capture,
            continue_after_resolution,
        )
        .map_err(|cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
        })?
    }
}
