//! Install-time completeness and acyclicity of settled upstream family dependencies.
use std::collections::{BTreeMap, BTreeSet};

use super::{denial, DeclaredProducerBinding, DenialKind};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use worth_foundational::facade::DeterminismContract;

impl DeclaredProducerBinding {
    pub(crate) fn supplies_settled_upstream(&self) -> bool {
        self.fresh_evaluation
            && self
                .input_reuse
                .is_some_and(|reuse| reuse.determinism() == DeterminismContract::CanonicalBitwise)
    }
}

pub(super) fn validate(
    declarations: &BTreeMap<String, DeclaredProducerBinding>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if declarations
        .values()
        .all(|producer| producer.settled_upstream_families.is_empty())
    {
        return Ok(());
    }

    let mut coverage = BTreeMap::<_, BTreeSet<_>>::new();
    for supplier in declarations
        .values()
        .filter(|p| p.supplies_settled_upstream())
    {
        coverage
            .entry(supplier.output_family.as_str())
            .or_default()
            .extend(supplier.applicability.iter().copied());
    }
    let complete: BTreeSet<_> = declarations
        .values()
        .filter(|producer| {
            coverage
                .get(producer.output_family.as_str())
                .is_some_and(|covered| producer.supported.iter().all(|case| covered.contains(case)))
        })
        .map(|producer| producer.output_family.as_str())
        .collect();

    let mut dependencies = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut dependents = BTreeMap::<&str, BTreeSet<&str>>::new();
    for producer in declarations.values() {
        let family = producer.output_family.as_str();
        for &upstream in &producer.settled_upstream_families {
            if !complete.contains(upstream) {
                return Err(denial(
                    DenialKind::ProducerBindingMeaningMismatch,
                    &producer.identity,
                ));
            }
            // Same-family ordering is a property of the selected instances.
            if upstream != family {
                dependencies.entry(family).or_default().insert(upstream);
                dependents.entry(upstream).or_default().insert(family);
            }
        }
    }
    let mut ready: Vec<_> = dependents
        .keys()
        .copied()
        .filter(|family| !dependencies.contains_key(family))
        .collect();
    while let Some(family) = ready.pop() {
        for &consumer in dependents.get(family).into_iter().flatten() {
            if let Some(parents) = dependencies.get_mut(consumer) {
                parents.remove(family);
                if parents.is_empty() {
                    dependencies.remove(consumer);
                    ready.push(consumer);
                }
            }
        }
    }
    if let Some((&family, _)) = dependencies.first_key_value() {
        return Err(denial(DenialKind::ProducerBindingMeaningMismatch, family));
    }
    Ok(())
}
