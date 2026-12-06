//! Candidate heads for every source partition in a producer-qualified output family.
use super::ProductCoordinate;
use super::RecordedOutput;
use super::SemanticSource;
use super::WorthQueryApplicationOutputLineage;
use super::WorthQueryCurrentOutputCandidate;
use super::WorthQueryCurrentOutputFamilyResolution;
use crate::equality_type_id::EqualityTypeId as TypeId;
use std::collections::BTreeSet;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
pub mod checkpoint_priors;
pub mod publication_heads;
pub use checkpoint_priors::CheckpointPriorSelectionDenial;
pub use checkpoint_priors::CheckpointPriorStructure;
pub use checkpoint_priors::NativePriorCheckpointOutput;
pub use publication_heads::PublicationHeads;
use worth_relational::facade::mvcc::CompanionPreflightStop;

impl WorthQueryApplicationOutputLineage {
    pub fn checkpoint_family_role(
        &self,
        binding: Option<TypeId>,
    ) -> Result<Option<(&str, &str)>, CheckpointPriorSelectionDenial> {
        let Some(binding) = binding else {
            return Ok(None);
        };
        let mut found = None;
        for (family, bindings) in &self.output_families {
            for (candidate, role) in bindings {
                if *candidate != binding {
                    continue;
                }
                if found.is_some() {
                    return Err(CheckpointPriorSelectionDenial::Structural(
                        CheckpointPriorStructure::DuplicateInstalledBinding,
                    ));
                }
                found = Some((family.as_str(), role.as_str()));
            }
        }
        Ok(found)
    }

    /// Every source an installed family recorded an output for, in source order.
    ///
    /// Complexity: O(recorded sources * the family's bindings).
    pub fn family_scopes(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
    ) -> Result<
        BTreeSet<worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding>,
        CompanionPreflightStop,
    > {
        let mut scopes = BTreeSet::new();
        let Some(bindings) = self.output_families.get(family) else {
            return Ok(scopes);
        };
        for source in self.by_source.keys() {
            execution
                .consult()
                .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
            let published = bindings.iter().any(|(binding, _)| {
                self.binding_identity(*binding).as_ref() == Some(&source.output_binding)
            });
            if published {
                scopes.insert(source.scope);
            }
        }
        Ok(scopes)
    }

    pub fn resolve_current_family(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime_authority: u64,
        schema: &ApplicationSchemaBindingIdentity,
        scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        family: &str,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        generation: u64,
    ) -> Result<WorthQueryCurrentOutputFamilyResolution, CompanionPreflightStop> {
        self.resolve_current_family_overlaid(
            execution,
            runtime_authority,
            schema,
            scope,
            family,
            occurrence,
            generation,
            &[],
            |_, _| Ok(true),
        )
    }

    pub fn resolve_current_family_overlaid(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime_authority: u64,
        schema: &ApplicationSchemaBindingIdentity,
        scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        family: &str,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        generation: u64,
        replaced: &[(Option<TypeId>, [u8; 32])],
        mut admits: impl FnMut(
            Option<[u8; 32]>,
            &RecordedOutput,
        ) -> Result<bool, CompanionPreflightStop>,
    ) -> Result<WorthQueryCurrentOutputFamilyResolution, CompanionPreflightStop> {
        execution
            .consult()
            .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
        let Some(bindings) = self.output_families.get(family) else {
            return Ok(WorthQueryCurrentOutputFamilyResolution {
                family_installed: false,
                ambiguous_publication: false,
                candidates: Vec::new(),
                sources: Vec::new(),
            });
        };
        let mut publications = PublicationHeads::default();
        let mut sources = Vec::with_capacity(bindings.len());
        for (output_binding, output_role) in bindings {
            execution
                .consult()
                .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
            let source = SemanticSource {
                runtime_authority,
                schema: schema.clone(),
                scope,
                output_binding: self
                    .binding_identity(*output_binding)
                    .expect("output family binding is installed"),
            };
            let overlaid: Vec<_> = replaced
                .iter()
                .filter(|(binding, _)| binding.is_none_or(|binding| binding == *output_binding))
                .map(|(_, partition)| *partition)
                .collect();
            sources.push((source.clone(), overlaid.clone()));
            if !self.by_source.contains_key(&source) {
                continue;
            }
            let mut coordinate = ProductCoordinate {
                occurrence,
                generation,
            };
            let mut seen = BTreeSet::new();
            let mut ancestry_depth = 0usize;
            loop {
                for (partition, publication) in self.family_partition_heads_matching(
                    execution,
                    &source,
                    coordinate,
                    &mut admits,
                )? {
                    execution
                        .consult()
                        .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
                    if partition.is_some_and(|partition| overlaid.contains(&partition)) {
                        continue;
                    }
                    if seen.insert(partition) {
                        publications.insert(
                            partition,
                            output_role,
                            *output_binding,
                            ancestry_depth,
                            publication,
                        );
                    }
                }
                let Some(parent) = self.origins.get(&coordinate.occurrence).copied() else {
                    break;
                };
                coordinate = parent;
                ancestry_depth = ancestry_depth
                    .checked_add(1)
                    .ok_or(CompanionPreflightStop::WorkCounterOverflow)?;
            }
        }
        let (heads, ambiguous_publication) = publications.finish();
        let candidates = heads
            .into_iter()
            .filter_map(|(role, recorded)| {
                self.implementation_is_current(recorded)
                    .then(|| WorthQueryCurrentOutputCandidate::from_recorded(recorded, role))
                    .flatten()
            })
            .collect();
        Ok(WorthQueryCurrentOutputFamilyResolution {
            family_installed: true,
            ambiguous_publication,
            candidates,
            sources,
        })
    }
}

mod court_doors_for_test;
