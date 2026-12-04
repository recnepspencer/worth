//! Completion aliases from the actual retained consumed-output closure.
use super::*;
use crate::domain_computation::primary_graph::output_lineage::consumed_output::EvidenceView;
use im::OrdSet;
use std::sync::Arc;

impl WorthQueryApplicationOutputLineage {
    pub fn supporting_publication_sources(
        &self,
        candidate: &WorthQueryCurrentOutputCandidate,
        aliases: &mut Vec<(SemanticSource, [u8; 32])>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let consumed = std::sync::Arc::clone(&candidate.consumed_outputs);
        let mut pending = Vec::new();
        let mut visited = OrdSet::new();
        self.push_supports(&consumed, &mut pending)?;
        while let Some(evidence) = pending.pop() {
            if visited.contains(evidence.identity()) {
                continue;
            }
            visited.insert(Arc::clone(evidence.identity()));
            if evidence.source_facts().is_none() {
                return Err(stop(Kind::IncompleteDependencyCoverage));
            }
            // This is the native recorded address, not a caller key. Missing
            // original custody cannot be promoted to a live source partition.
            let identity = evidence.identity();
            let (occurrence, generation, slot) = identity.address();
            let source = identity.source();

            let record = self
                .by_source
                .get(source)
                .and_then(|rows| rows.get(&occurrence))
                .and_then(|rows| rows.get(&generation))
                .and_then(|rows| rows.get(slot))
                .and_then(|row| row.get())
                .filter(|row| row.settlement_identity.as_ref() == identity.as_ref())
                .ok_or_else(|| stop(Kind::IncompleteDependencyCoverage))?;
            let partition = record
                .source_partition_identity
                .ok_or_else(|| stop(Kind::IncompleteDependencyCoverage))?;
            let mut family = None;
            for bindings in self.output_families.values() {
                for (binding, _) in bindings {
                    if self.binding_identity(*binding).as_ref() == Some(&source.output_binding)
                        && family.replace(bindings).is_some()
                    {
                        return Err(stop(Kind::IncompleteDependencyCoverage));
                    }
                }
            }
            let family = family.ok_or_else(|| stop(Kind::ProducerUnavailable))?;
            for (binding, _) in family {
                crate::domain_computation::primary_graph::output_lineage::consumed_output::reserve_pending(aliases, 1)
                    .map_err(|stop| crate::domain_computation::primary_graph::output_reuse::verification_denial(stop, "availability completion aliases"))?;
                let mut alias = source.clone();
                alias.output_binding = self
                    .binding_identity(*binding)
                    .ok_or_else(|| stop(Kind::ProducerUnavailable))?;
                aliases.push((alias, partition));
            }
            self.push_supports(evidence.upstream(), &mut pending)?;
        }
        Ok(())
    }
    fn push_supports<'a>(
        &self,
        values: &'a [crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence],
        pending: &mut Vec<EvidenceView<'a>>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        crate::domain_computation::primary_graph::output_lineage::consumed_output::reserve_pending(
            pending,
            values.len(),
        )
        .map_err(|stop| {
            crate::domain_computation::primary_graph::output_reuse::verification_denial(
                stop,
                "availability support closure",
            )
        })?;
        pending.extend(values.iter().map(EvidenceView::from));
        Ok(())
    }
}
