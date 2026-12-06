//! Committed family members certified at the operation's pinned source.
use super::super::certified_correspondence::{
    CertifiedFamilySelection, CertifiedOutputCorrespondence,
};
use super::*;
use crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence;
use crate::domain_computation::primary_graph::output_lineage::{
    current_selection::owned::OwnedFamilyFrontier, ProductCoordinate,
};
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_execution_contracts::facade::ConsumedOutputVerification;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    pub(super) fn current_correspondences<Family, Producer>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        producer: &WorthQueryInvariantEntityIdentity<Schema, Producer>,
        native: &worth_relational::facade::runtime::RelationalRuntime,
        replaced: &[(Option<TypeId>, [u8; 32])],
        applied: bool,
    ) -> Result<CertifiedFamilySelection, WorthQueryCurrentOutputDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        Family::Source: ApplicationQueryBinding<Schema>,
        <Family::Source as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeBinding<Schema, Scope = Producer>,
        Producer: ApplicationEntityMarkerIdentity<Schema> + OperationReads<Operation> + 'static,
    {
        let cache_key = (TypeId::of::<Family>(), producer.entity_id());
        if replaced.is_empty()
            && let Some(cached) = self.reader.current_output_families.get(&cache_key)
        {
            return Ok(cached.clone());
        }
        let occurrence = self.reader.selected_product_occurrence.ok_or_else(|| {
            WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::FamilyUnavailable,
                Family::IDENTITY,
            )
        })?;
        let generation = self.reader.selected_product_generation.ok_or_else(|| {
            WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::FamilyUnavailable,
                Family::IDENTITY,
            )
        })?;
        self.charge_current_output_work(1, Family::IDENTITY)?;
        let selected_native_root = native
            .read_truth()
            .positioned_snapshot(self.reader.snapshot)
            .map_err(|_| {
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                    Family::IDENTITY,
                )
            })?;
        let publication_image = self
            .reader
            .invalidation_owner
            .selection_publication_image(&selected_native_root)
            .map_err(|stop| self.current_selection_stop(stop, Family::IDENTITY))?;
        self.require_current_output_budget(1, Family::IDENTITY)?;
        let (resolution, owned) = (|| {
            let mut lineage = self.reader.output_lineage.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let scope = worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(
                producer.entity_id(),
            );
            let mut owned = None;
            if let Some(product) = self.selected_product {
                owned = lineage.select_owned_family(
                    execution, self.reader.application_publication, self.reader.layout,
                    product.relational_basis(), Family::IDENTITY, scope,
                )?;
                if let Some(partitions) = &owned {
                    for selection in partitions.values() {
                        lineage.readmit_selected_owned_output(
                            execution, self.runtime_authority.as_u64(), self.binding_identity,
                            product.observation(), selection,
                        )?;
                    }
                }
            }
            let resolution = lineage.resolve_current_family_overlaid(
                execution, self.runtime_authority.as_u64(), self.binding_identity,
                scope, Family::IDENTITY, occurrence, generation, replaced,
                |partition, row| {
                    let Some(owned) = &owned else { return Ok(true) };
                    let Some(selection) = partition.and_then(|partition| owned.get(&partition)) else {
                        return Ok(false);
                    };
                    selection.admits(execution, row)
                },
            )?;
            let frontier = owned.map(|selected| OwnedFamilyFrontier::observe(
                &self.reader.application_publication.expect("Native selected an installed owned family").native,
                selected,
            ));
            Ok((resolution, frontier))
        })()
        .map_err(|stop| {
            if let worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause) = stop {
                return WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::ExecutionRequest(cause), Family::IDENTITY);
            }
            self.reader.work_budget.mark_exceeded();
            WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::WorkBudgetExceeded, Family::IDENTITY,
            )
        })?;
        if !resolution.family_installed {
            return Err(WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::FamilyUnavailable,
                Family::IDENTITY,
            ));
        }
        if resolution.ambiguous_publication {
            return Err(WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                Family::IDENTITY,
            ));
        }

        let mut current = Vec::new();
        let mut retained_selected_native_root = None;
        let mut stale = false;
        let mut requested_output = None;
        let mut obsolete = false;
        let mut excluded = Vec::new();
        for (ordinal, candidate) in resolution.candidates.iter().enumerate() {
            self.charge_current_output_work(1, Family::IDENTITY)?;
            let Some(verification) = self.verify_current_candidate(
                execution,
                candidate,
                native,
                &selected_native_root,
                Family::IDENTITY,
            )?
            else {
                excluded.push(ordinal);
                stale = true;
                continue;
            };
            match verification {
                candidate_verification::VerifiedCandidate::Current { facts, witness } => {
                    let computation = facts.computation();
                    let evidence = ConsumedOutputEvidence::new(
                        computation,
                        std::sync::Arc::clone(&candidate.settlement_identity),
                        facts.clone(),
                        std::sync::Arc::clone(&candidate.consumed_outputs),
                        candidate.verification_requirement,
                        witness,
                        std::sync::Arc::clone(retained_selected_native_root.get_or_insert_with(
                            || std::sync::Arc::new(selected_native_root.clone()),
                        )),
                    );
                    self.reader
                        .consumed_outputs
                        .entry(std::sync::Arc::clone(&candidate.settlement_identity))
                        .or_insert(evidence);
                    current.push(CertifiedOutputCorrespondence::new(
                        computation,
                        candidate.correspondence.clone(),
                        candidate.output_role.clone(),
                    ));
                }
                candidate_verification::VerifiedCandidate::Changed(
                    ConsumedOutputVerification::ChangedDirectFact(fact_ordinal),
                ) => {
                    excluded.push(ordinal);
                    if candidate.observed_source_facts.for_comparison().is_some_and(|facts| matches!(facts.get(fact_ordinal), Some(WorthQueryApplicationObservedFact::SourceEntity { entity_id }) if *entity_id == producer.entity_id()))
                    {
                        obsolete = true;
                    } else {
                        stale = true;
                        requested_output = Some(self.retain_requested_output(candidate, &selected_native_root)?);
                    }
                }
                candidate_verification::VerifiedCandidate::Changed(_) => {
                    excluded.push(ordinal);
                    stale = true;
                    requested_output =
                        Some(self.retain_requested_output(candidate, &selected_native_root)?);
                }
            }
        }
        if current.is_empty() && obsolete {
            return Err(WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                Family::IDENTITY,
            ));
        }
        if current.is_empty() && stale && !applied {
            let mut denial = WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::StaleSource,
                Family::IDENTITY,
            );
            denial.requested_output = requested_output;
            return Err(denial);
        }
        let frontier = SelectedFamilyFrontier::observe(
            ProductCoordinate {
                occurrence,
                generation,
            },
            replaced,
            selected_native_root.clone(),
            &resolution,
            excluded,
            publication_image.as_deref(),
            &self.reader.invalidation_owner,
            &self.reader.output_lineage,
            owned,
        );
        let selected = CertifiedFamilySelection {
            correspondences: current,
            frontier,
        };
        if replaced.is_empty() {
            self.reader
                .current_output_families
                .insert(cache_key, selected.clone());
        }
        Ok(selected)
    }
}
