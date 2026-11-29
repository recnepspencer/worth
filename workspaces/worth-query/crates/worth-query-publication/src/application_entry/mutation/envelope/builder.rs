//! Stage order and tokens are request-owned; only execute performs work.
use super::*;
pub struct DeclaredEditOrder;
pub struct OrderedEditOrder;
pub struct NoEditStages<Order = DeclaredEditOrder>(pub(super) PhantomData<fn() -> Order>);
pub struct WithEditStage<Previous, Stage> {
    pub(super) previous: Previous,
    pub(super) stage: Stage,
}
pub struct WorthQueryEditEnvelope<'a, S, Stages> {
    pub(super) context: EnvelopeContext<'a, S>,
    pub(super) stages: Stages,
    pub(super) brand: Arc<()>,
}
pub struct WorthQueryKeyedEditEnvelope<'a, S, Stages, Key> {
    pub(super) envelope: WorthQueryEditEnvelope<'a, S, Stages>,
    pub(super) key: Key,
}
impl<'a, S: ApplicationSchema> WorthQueryApplicationRequest<'a, 'a, 'a, S> {
    pub fn edit_envelope(&self) -> WorthQueryEditEnvelope<'a, S, NoEditStages> {
        WorthQueryEditEnvelope {
            context: EnvelopeContext {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
                order: ApplicationEditEnvelopeOrder::DeclaredDependencies,
            },
            stages: NoEditStages(PhantomData),
            brand: Arc::new(()),
        }
    }
}
impl<'a, S: ApplicationSchema> WorthQueryEditEnvelope<'a, S, NoEditStages> {
    /// Chooses positioned execution before the first stage is authored.
    pub fn ordered(self) -> WorthQueryEditEnvelope<'a, S, NoEditStages<OrderedEditOrder>> {
        WorthQueryEditEnvelope {
            context: EnvelopeContext {
                order: ApplicationEditEnvelopeOrder::OrderedAuthored,
                ..self.context
            },
            stages: NoEditStages(PhantomData),
            brand: self.brand,
        }
    }
}
impl<'a, S: ApplicationSchema, Stages> WorthQueryEditEnvelope<'a, S, Stages> {
    pub fn stage<Root, Intent>(
        self,
        intent: Intent,
    ) -> WorthQueryEditEnvelope<'a, S, WithEditStage<Stages, entry::TypedEntry<S, Intent, Root>>>
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        self.stage_with_controls(intent, (), WorthQueryEditStageControls::default())
    }

    /// Appends a stage with its original typed source expectation.
    pub fn stage_with_source<Root, Intent, Source>(
        self,
        intent: Intent,
        source: Source,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
        Source: super::source::EditStageSource<S, Intent>,
    {
        self.stage_with_controls(intent, source, WorthQueryEditStageControls::default())
    }

    pub fn stage_with_controls<Root, Intent, Source>(
        self,
        intent: Intent,
        source: Source,
        controls: WorthQueryEditStageControls<S, Intent>,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        self.stage_with_key(intent, source, controls, WorthQuerySharedEditStageKey)
    }

    /// Adds an authored stage with an explicit or derived typed key.
    pub fn stage_with_key<Root, Intent, Source, KeyMode>(
        self,
        intent: Intent,
        source: Source,
        controls: WorthQueryEditStageControls<S, Intent>,
        key_mode: KeyMode,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source, KeyMode>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        WorthQueryEditEnvelope {
            context: self.context,
            brand: self.brand,
            stages: WithEditStage {
                previous: self.stages,
                stage: entry::TypedEntry::new(intent, source, controls, key_mode),
            },
        }
    }
    pub fn idempotency<Key>(self, key: Key) -> WorthQueryKeyedEditEnvelope<'a, S, Stages, Key> {
        WorthQueryKeyedEditEnvelope {
            envelope: self,
            key,
        }
    }
}
impl<S, Previous, Root, Intent, Source, KeyMode>
    WorthQueryEditEnvelope<
        '_,
        S,
        WithEditStage<Previous, entry::TypedEntry<S, Intent, Root, Source, KeyMode>>,
    >
where
    S: ApplicationSchema,
    Previous: EditStageList<S>,
    Intent: ApplicationMutationIntent<S>,
{
    /// Retains typed access to the last stage's live result or domain refusal.
    pub fn last_stage_token(
        &self,
    ) -> WorthQueryEditStageToken<
        <Intent::Binding as ApplicationMutationBinding<S>>::Result,
        <Intent::Binding as ApplicationMutationBinding<S>>::Denial,
    > {
        WorthQueryEditStageToken {
            brand: self.brand.clone(),
            ordinal: self.stages.previous.len(),
            values: self.stages.stage.values.settled.clone(),
        }
    }
}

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
        let mut entries = Vec::new();
        self.envelope.stages.entries(&mut entries);
        if entries.is_empty() {
            return Ok(WorthQueryEditEnvelopeOutcome::Empty);
        }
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
        let mut captured = Vec::new();
        for (ordinal, entry) in entries.iter().enumerate() {
            captured.push(entry.secondary(context, program, phase, &key, ordinal)?);
        }
        if let Some(stage) = captured
            .iter()
            .skip(1)
            .find(|stage| !stage.same_admitted_basis(&captured[0]))
        {
            return Ok(WorthQueryEditEnvelopeOutcome::AdmissionBasisChanged(
                stage.subject(),
            ));
        }
        let admissions = captured.clone();
        let continue_after_resolution = |resolution: AuthoredEnvelopeResolution<'_>| {
            let unseen = match resolution {
                AuthoredEnvelopeResolution::Recorded(resolution) => {
                    return super::replay::recorded(resolution).map_err(envelope_failure);
                }
                AuthoredEnvelopeResolution::Unseen(unseen) => unseen,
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
            if order.is_err() {
                if let Some((ordinal, entry, cause)) =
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
                    receipt.stages = entries.iter().map(|entry| entry.retain_commit()).collect();
                    Ok(WorthQueryEditEnvelopeOutcome::Committed(receipt))
                }
                WorthQueryEditEnvelopeOutcome::Uncommitted(mut outcome) => {
                    for (ordinal, entry) in entries.iter().enumerate() {
                        match entry.take_failure(&brand, ordinal, outcome) {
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
            &admissions,
            intent,
            purpose,
            continue_after_resolution,
        )
        .map_err(|cause| {
            WorthQueryEditEnvelopeExecutionDenial::envelope(Program::IDENTITY.as_str(), cause)
        })?
    }
}
