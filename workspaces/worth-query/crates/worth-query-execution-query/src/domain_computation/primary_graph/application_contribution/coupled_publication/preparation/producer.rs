//! Prepare and append the producer currently owed by the authored stages.
use super::*;

impl<'a, 'run, 'phase, S: ApplicationSchema> CoupledApplicationAssembly<'a, 'run, 'phase, S> {
    pub fn prepare_one(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before_pin: &worth_relational::facade::runtime::RelationalPinnedRead,
        demand: &crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<Option<synchronous_outputs::AppliedOutputParent>, CoupledSourceReadStop> {
        let read = self.read_source_one(execution, before_pin, demand, candidate)?;
        self.prepare_read_one(execution, before_pin, demand, candidate, read, None)
    }

    pub(in crate::domain_computation::primary_graph::application_contribution::coupled_publication) fn prepare_read_one(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before_pin: &worth_relational::facade::runtime::RelationalPinnedRead,
        demand: &crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        source: execution::CoupledSourceRead,
        captured: Option<(
            Box<dyn execution::CapturedProducerInputRead>,
            std::any::TypeId,
            Option<super::succession::ContinuedChain>,
        )>,
    ) -> Result<Option<synchronous_outputs::AppliedOutputParent>, CoupledSourceReadStop> {
        let principal = self.principal.ok_or_else(|| {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "coupled producer authentication",
            )
        })?;
        let source = match source {
            execution::CoupledSourceRead::Route { .. } => unreachable!("ordinary source read"),
            execution::CoupledSourceRead::Retiring => return Ok(None),
            execution::CoupledSourceRead::Restored { scope, input } => {
                return Ok(Some(synchronous_outputs::AppliedOutputParent::new(
                    candidate.pin_source(execution)?,
                    scope,
                    Some(input),
                )));
            }
            execution::CoupledSourceRead::Prepared(index) => {
                let writers = self.writers.borrow();
                let writer = writers.get(index).ok_or_else(|| {
                    WorthQueryOutputDemandDenial::new(
                        WorthQueryOutputDemandDenialKind::ForeignSettlement,
                        demand.family,
                    )
                })?;
                if writer.producer.declaration.output_family_type != demand.family_type
                    || writer.producer.declaration.source_type != demand.source_binding_type
                {
                    return Err(WorthQueryOutputDemandDenial::new(
                        WorthQueryOutputDemandDenialKind::ForeignSettlement,
                        demand.family,
                    )
                    .into());
                }
                return Ok(Some(
                    synchronous_outputs::AppliedOutputParent::new(
                        candidate.pin_source(execution)?,
                        writer.meaning.source_scope,
                        candidate.applied_output_input(execution, &writer.meaning)?,
                    )
                    .identified(writer.produces)
                    .freshly_applied(),
                ));
            }
            execution::CoupledSourceRead::Verified(parent) => {
                return self
                    .retain_verified_parent(execution, parent, candidate)
                    .map(Some);
            }
            execution::CoupledSourceRead::Source(source) => source,
        };
        let producer = self.select_producer(demand, &source)?;
        self.start_producer_round(
            execution,
            source.scope,
            demand.family,
            source.partition,
            &producer.declaration.identity,
        )?;
        // A reopened route that already has a part continues its chain (§1.5).
        let (captured, chain) = match captured {
            Some((inputs, component, chain)) => (Some((inputs, component)), chain),
            None => (
                None,
                self.continued_chain(
                    execution,
                    candidate,
                    demand.family,
                    source.scope,
                    &source.partition,
                )?,
            ),
        };
        let pin = candidate.pin_source(execution)?;
        let (prepared, reads) = self.deciding(|| {
            producer.coupled_executor().prepare_coupled_writer(
                self.phase,
                self.coordination,
                self.application,
                principal,
                self.request,
                self.before,
                before_pin,
                &pin,
                chain.as_ref().map(|chain| &chain.own),
                self,
                &*candidate,
                source,
                producer.edition,
                captured,
            )
        });
        let prepared = prepared
            .map_err(|stop| self.successor_prepare_stop(candidate, chain.as_ref(), stop))?;
        let PreparedCoupledWriter {
            writer,
            publication,
            mut batch,
            content,
            mut naming,
        } = prepared;
        // Keep the session even when Native requests an ordinary symbol retry;
        // the next actual assembly round closes it before rerunning the handler.
        let meaning = publication
            .producing_meaning()
            .expect("installed producer participant")
            .clone();
        let source_scope = meaning.source_scope;
        let position = self.applied_position() + 1;
        let produces = self.next_read();
        self.record_consumption(execution, &self.consuming(), produces)?;
        if let Some(chain) = &chain {
            self.require_independent(execution, candidate, chain, writer.session())?;
            self.rekey_original(chain.index, writer.session(), &mut batch, naming.as_mut());
        }
        let next = CoupledWriter {
            position,
            owed: self.owing(),
            consumes: self.consuming(),
            produces,
            producer: std::sync::Arc::clone(producer),
            stage: Some(CoupledWriterStage::Inspected(writer)),
            meaning: meaning.clone(),
            head_key: None,
        };
        let chain = chain.map(|chain| chain.index);
        let index = self.append_round(
            execution,
            candidate,
            chain,
            next,
            (publication, content, batch, naming),
        )?;
        self.adopt_pending_reads(super::candidate_reads::ReadOwner::Part(index), reads);
        let owed = self.writers.borrow()[index].owed.position();
        // Only an owned route can derive its chain's next round: Native's own
        // predicate (`next_producer_round`). Any other participant (ordinary,
        // or an independent publication) is neither registered for reopen nor
        // reopenable as its parent's consumer; its changed reads stay with
        // final qualification.
        let continues = candidate.continues_owned_route(index);
        self.mark_append(
            execution,
            candidate,
            super::AppendedMember::Part {
                index,
                position,
                owed,
                meaning: meaning.clone(),
                continues,
            },
        )?;
        if continues {
            self.register_part(execution, index, produces)?;
        }
        let entities = candidate
            .appended_output_entities(execution, &producer.declaration.identity, &meaning)?
            .expect("Native appended this participant");
        let after_own = candidate.pin_source(execution)?;
        let writers = self.writers.borrow();
        let Some(CoupledWriterStage::Inspected(writer)) = writers[index].stage.as_ref() else {
            unreachable!("actual appended writer")
        };
        self.application
            .runtime
            .primary_provider
            .retain_coupled_after_own(
                writer.session(),
                after_own.clone(),
                crate::domain_computation::primary_graph::provider::AppliedParticipantOutputs {
                    producer: producer.declaration.identity.to_string(),
                    meaning: meaning.clone(),
                    entities,
                },
            );
        let writer = &writers[index];
        let input = candidate.applied_output_input(execution, &writer.meaning)?;
        Ok(Some(
            synchronous_outputs::AppliedOutputParent::new(after_own, source_scope, input)
                .identified(writer.produces)
                .freshly_applied(),
        ))
    }
}
