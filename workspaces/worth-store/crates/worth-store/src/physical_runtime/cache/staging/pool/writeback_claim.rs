use super::*;

impl PoolInner {
    pub(super) fn claim_writeback(
        self: &Arc<Self>,
        allocation: ForegroundWriteAllocationGrant,
        key: PhysicalFrameKey,
    ) -> Result<PhysicalWritebackClaim, PhysicalResidencyDenial> {
        self.validate_key(key)?;
        allocation.scope_for(self)?;
        let mut state = self.lock();
        let kind = super::super::PhysicalSpeculativeWorkKind::WriteBehind;
        state.accounting.attempt_speculative(kind);
        let claim = match self.prepare_writeback_claim(&mut state, key, allocation.bytes()) {
            Ok(claim) => claim,
            Err(denial) => {
                state.accounting.record_speculative_denial(kind);
                return Err(denial);
            }
        };
        state
            .frames
            .get_mut(&key.coordinate)
            .expect("validated staged frame")
            .writeback_claimed = true;
        state.accounting.admit_speculative(kind, 1);
        state.accounting.claim_writeback(1);
        Ok(PhysicalWritebackClaim {
            owner: Arc::clone(self),
            key,
            bytes: claim.bytes,
            range_posture: claim.range_posture,
            arena_identity: claim.arena_identity,
            _allocation: allocation,
            armed: true,
        })
    }

    fn prepare_writeback_claim(
        &self,
        state: &mut PoolState,
        key: PhysicalFrameKey,
        granted: u64,
    ) -> Result<WritebackImage, PhysicalResidencyDenial> {
        if !state.accepting {
            return Err(Self::deny(state, PhysicalResidencyDenial::PoolClosed));
        }
        let image = self
            .writeback_image(state, key)
            .map_err(|denial| Self::deny(state, denial))?;
        let required = image.bytes.len() as u64;
        if granted != required {
            return Err(Self::deny(
                state,
                PhysicalResidencyDenial::WritebackAllocationMismatch { granted, required },
            ));
        }
        let kind = super::super::PhysicalSpeculativeWorkKind::WriteBehind;
        let current = state.accounting.active_speculative_frames(kind);
        let limit = self.limits.speculative_frames(kind);
        if current >= limit {
            return Err(self.pressure(
                state,
                PhysicalResidencyPressureDemand {
                    authority: super::super::ResidencyLimitAuthority::ScopedReservationCeiling,
                    dimension: PhysicalResidencyDimension::SpeculativeFrames(kind),
                    scope: PhysicalOperationAllocationScope::ForegroundWrite,
                    requested: 1,
                    current: u64::from(current),
                    limit: u64::from(limit),
                },
            ));
        }
        Ok(image)
    }

    fn writeback_image(
        &self,
        state: &PoolState,
        key: PhysicalFrameKey,
    ) -> Result<WritebackImage, PhysicalResidencyDenial> {
        use PhysicalResidencyDenial as Denial;
        let entry = state
            .frames
            .get(&key.coordinate)
            .ok_or(Denial::WriteBackFrameNotDirty)?;
        let FrameState::Resident(bytes) = &entry.state else {
            return Err(Denial::WriteBackFrameNotDirty);
        };
        if !entry.dirty {
            return Err(Denial::WriteBackFrameNotDirty);
        }
        if entry.writeback_claimed {
            return Err(Denial::WriteBackFrameAlreadyClaimed);
        }
        let ledger = self.cache.read_ledger();
        let range = arena_range(key.coordinate);
        if range.is_some_and(|range| ledger.fences(range)) {
            return Err(Denial::WriteBackRangeFenced);
        }
        if entry.arena_generation != range.map(|range| ledger.generation(range)) {
            return Err(Denial::StaleArenaGeneration);
        }
        Ok(WritebackImage {
            bytes: Arc::clone(bytes),
            range_posture: entry.origin.writeback_range_posture(key.coordinate),
            arena_identity: entry.arena_identity(key.coordinate),
        })
    }

    pub(in crate::physical_runtime::cache::staging) fn complete_writeback_claim(
        &self,
        key: PhysicalFrameKey,
    ) -> Result<(), PhysicalResidencyDenial> {
        let mut state = self.lock();
        if !state.accepting {
            return Err(Self::deny(&mut state, PhysicalResidencyDenial::PoolClosed));
        }
        let Some(entry) = state.frames.get_mut(&key.coordinate) else {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::WriteBackFrameNotDirty,
            ));
        };
        if !entry.dirty || !entry.writeback_claimed {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::WriteBackFrameNotDirty,
            ));
        }
        entry.dirty = false;
        entry.dirty_generation = None;
        entry.writeback_claimed = false;
        if entry.origin != FrameOrigin::Candidate {
            entry.invalidate_integrity_validation();
        }
        let coordinate = key.coordinate();
        #[cfg(any(test, feature = "certification-test-authority"))]
        if entry.origin == FrameOrigin::DirtyReplacement {
            self.cache.invalidate_replacement(coordinate);
        }
        let catalog_image = cfg!(feature = "certification-test-authority")
            || coordinate.artifact() != RecordArtifactFile::BootstrapCatalog;
        if let FrameState::Resident(bytes) = &entry.state
            && catalog_image
            && !matches!(
                coordinate.artifact(),
                RecordArtifactFile::CurrentRootSelector
                    | RecordArtifactFile::PreviousRootSelector
                    | RecordArtifactFile::RootSelectorCandidate { .. }
                    | RecordArtifactFile::CatalogCandidate { .. }
            )
        {
            let key = crate::physical_runtime::cache::FrameKey::new(
                coordinate,
                entry
                    .arena_generation
                    .unwrap_or(worth_store_physical_format::ExtentAllocationGeneration::OPENED),
            );
            self.cache.publish_written(key, bytes);
        }
        let was_candidate = entry.origin.is_candidate();
        entry.origin = FrameOrigin::Fault;
        state.accounting.mark_clean(was_candidate, true);
        release_claim_accounting(&mut state);
        state.release_materialized_frame(key.coordinate);
        Ok(())
    }

    pub(in crate::physical_runtime::cache::staging) fn release_writeback_claim(
        &self,
        key: PhysicalFrameKey,
    ) {
        let mut state = self.lock();
        if let Some(entry) = state.frames.get_mut(&key.coordinate) {
            entry.writeback_claimed = false;
        }
        release_claim_accounting(&mut state);
    }
}

fn release_claim_accounting(state: &mut PoolState) {
    state
        .accounting
        .release_speculative(super::super::PhysicalSpeculativeWorkKind::WriteBehind, 1);
    state.accounting.release_writeback(1);
}

struct WritebackImage {
    bytes: Arc<crate::physical_runtime::cache::FrameBytes>,
    range_posture: super::super::PhysicalWritebackRangePosture,
    arena_identity: Option<worth_store_physical_format::ArenaExtentFrameIdentity>,
}
