//! Full construction is distinct from predecessor-required maintenance.
use super::*;
impl PartitionContentCommitment {
    pub fn capture(
        lane: &ReconstructionLane<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition: &PartitionState,
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        lane.recover(execution, |lane, work| {
            for prefix in partition
                .entity_arena
                .history_prefixes
                .iter()
                .chain(partition.relation_arena.history_prefixes.iter())
            {
                work.prepare(1, 0)?;
                if prefix.is_some() {
                    return Err(PartitionContentDigestError::InvalidHistoryCoverage);
                }
            }
            Self::capture_seeded(
                lane,
                work,
                Some(execution),
                partition,
                symbols,
                Self::default(),
                None,
            )
        })
    }
    /// Prefix openings must already have been authenticated by Head admission.
    pub fn capture_layered(
        lane: &ReconstructionLane<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition: &PartitionState,
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        lane.recover(execution, |lane, work| {
            Self::capture_seeded(
                lane,
                work,
                Some(execution),
                partition,
                symbols,
                Self::default(),
                None,
            )
        })
    }
    pub(super) fn capture_seeded(
        lane: &ReconstructionLane<'_>,
        work: &mut ReconstructionWork<'_, '_>,
        request: request_admission::Request<'_, '_, '_>,
        partition: &PartitionState,
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
        mut seed: Self,
        physical: Option<&[u64]>,
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        let mut hashed = seed.entities.rebuild(
            lane,
            work,
            request,
            &partition.entity_arena,
            symbols,
            |extra, symbols, work| {
                if let Some(fingerprint) = extra.structural_fingerprint {
                    let family = symbols.resolve(fingerprint.family).ok_or(
                        PartitionContentDigestError::UnresolvedContentSymbol(fingerprint.family),
                    )?;
                    request_admission::charge(request, family.len() as u64)?;
                }
                admission::hash_controlled(
                    b"entity-extra",
                    &entity_extra_material(extra, symbols)?,
                    work,
                )
            },
            physical,
        )?;
        hashed += seed.relations.rebuild(
            lane,
            work,
            request,
            &partition.relation_arena,
            symbols,
            |extra, _, work| admission::hash_controlled(b"relation-extra", extra, work),
            physical,
        )?;
        hashed += seed
            .adjacency
            .rebuild(lane, work, request, &partition.adjacency)?;
        hashed +=
            seed.reverse_adjacency
                .rebuild(lane, work, request, &partition.reverse_adjacency)?;
        Ok((seed, hashed))
    }
}

#[cfg(test)]
impl PartitionContentCommitment {
    pub fn capture_oracle(
        partition: &PartitionState,
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        crate::storage::residency::resident_history::with_reconstruction_fixture(|lane| {
            Self::capture_fixture(lane, partition, symbols)
        })
    }
}
impl PartitionContentCommitment {
    pub(super) fn capture_fixture(
        lane: &ReconstructionLane<'_>,
        partition: &PartitionState,
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        if partition
            .entity_arena
            .history_prefixes
            .iter()
            .chain(partition.relation_arena.history_prefixes.iter())
            .any(Option::is_some)
        {
            return Err(PartitionContentDigestError::InvalidHistoryCoverage);
        }
        crate::storage::residency::resident_history::run_fixture_reconstruction(
            lane,
            |lane, work| {
                Self::capture_seeded(lane, work, None, partition, symbols, Self::default(), None)
            },
        )
    }
}
