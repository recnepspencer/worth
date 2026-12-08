use super::{CacheEntry, CacheShard};

impl CacheShard {
    #[cfg(any(test, feature = "certification-test-authority"))]
    pub(in crate::physical_runtime::cache) fn invalidate_replacement(
        &mut self,
        changed: worth_store_physical_format::RecordFrameCoordinate,
    ) {
        self.detach_matching(|key| {
            let cached = key.coordinate();
            cached.artifact() == changed.artifact()
                && cached.offset() < changed.offset() + u64::from(changed.length())
                && changed.offset() < cached.offset() + u64::from(cached.length())
        });
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::cache) fn invalidate_catalog(&mut self) {
        self.detach_matching(|key| {
            key.coordinate().artifact()
                == worth_store_physical_format::RecordArtifactFile::BootstrapCatalog
        });
    }

    pub(in crate::physical_runtime::cache) fn clear_integrity_validation(&self) {
        for entry in self.entries.values() {
            if let CacheEntry::Resident(frame) = entry {
                frame.bytes.clear_validation();
            }
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::cache) fn drain_unpinned(&mut self) -> u64 {
        let keys = self
            .visible
            .values()
            .filter_map(|id| match &self.entries[id] {
                CacheEntry::Resident(frame) if frame.pin_count == 0 => Some(frame.key),
                _ => None,
            })
            .collect::<Vec<_>>();
        for key in &keys {
            self.evict_clean(*key);
        }
        keys.len() as u64
    }
}
