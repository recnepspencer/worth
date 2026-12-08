use std::io;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use super::pin::FrameLoad;
use super::shard::PinDecision;
use super::{
    FrameAddress, FrameBytes, FrameCacheDenial, FrameKey, PhysicalFrameCache, PinnedFrameGuard,
};

enum ReadAdmission<'a> {
    Hit(PinnedFrameGuard<'a>),
    Load(FrameLoad<'a>),
    Pressure,
}

impl PhysicalFrameCache {
    /// Reserves bytes before invoking the loader outside all locks.
    pub(in crate::physical_runtime) fn load_admitted(
        &self,
        key: FrameKey,
        release_lookup: impl FnOnce(),
        load: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> Result<PinnedFrameGuard<'_>, FrameCacheDenial> {
        let len = key.byte_len();
        let mut admission = self.admit_read(key, true)?;
        if let ReadAdmission::Pressure = admission {
            for shard in self.other_shards(key.address()) {
                shard.lock().reclaim(len, shard.counters);
                if self.budget.has_room(len) {
                    admission = self.admit_read(key, false)?;
                    if !matches!(admission, ReadAdmission::Pressure) {
                        break;
                    }
                }
            }
            if matches!(admission, ReadAdmission::Pressure) {
                admission = self.admit_read(key, false)?;
            }
        }
        match admission {
            ReadAdmission::Hit(pin) => Ok(pin),
            ReadAdmission::Load(reservation) => {
                // The media loader obtains the permit for its own canonical dispatch.
                release_lookup();
                reservation.fill(load)
            }
            ReadAdmission::Pressure => Err(self.capacity_denial(len)),
        }
    }

    fn admit_read(
        &self,
        key: FrameKey,
        count_miss: bool,
    ) -> Result<ReadAdmission<'_>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        let ledger = key.extent_range().map(|_| self.read_ledger());
        if let Some(ledger) = &ledger
            && let Err(denial) = ledger.check_key(key)
        {
            if count_miss {
                shard.counters.misses.fetch_add(1, Relaxed);
            }
            return Err(denial);
        }
        let mut state = shard.lock();
        match state.pin(key, shard, count_miss)? {
            PinDecision::Hit(pin) => Ok(ReadAdmission::Hit(pin)),
            PinDecision::Loading => Err(FrameCacheDenial::LoadInProgress),
            PinDecision::Miss if key.byte_len() > self.budget.capacity => {
                Err(FrameCacheDenial::ExceedsCapacity {
                    capacity_bytes: self.budget.capacity,
                    requested_bytes: key.byte_len(),
                })
            }
            PinDecision::Miss => Ok(state
                .reserve_load(key, &self.extent_ledger, shard)?
                .map_or(ReadAdmission::Pressure, ReadAdmission::Load)),
        }
    }

    fn capacity_denial(&self, requested_bytes: usize) -> FrameCacheDenial {
        let (pinned_bytes, reserved_bytes) =
            self.shards
                .iter()
                .fold((0usize, 0usize), |(pins, loads), shard| {
                    let (pinned, reserved) = shard
                        .lock()
                        .expect("physical frame cache shard poisoned")
                        .in_use_bytes();
                    (pins.saturating_add(pinned), loads.saturating_add(reserved))
                });
        let capacity_bytes = self.budget.capacity;
        if requested_bytes > capacity_bytes.saturating_sub(pinned_bytes) {
            FrameCacheDenial::CapacityPinned {
                capacity_bytes,
                pinned_bytes,
                requested_bytes,
            }
        } else {
            FrameCacheDenial::CapacityReserved {
                capacity_bytes,
                reserved_bytes,
                requested_bytes,
            }
        }
    }

    /// Looks only for an already settled writeback image of a mutable artifact.
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn pin_published_exact(
        &self,
        key: FrameKey,
    ) -> Result<Option<PinnedFrameGuard<'_>>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        match shard.lock().pin(key, shard, false)? {
            PinDecision::Hit(pin) => Ok(Some(pin)),
            PinDecision::Miss | PinDecision::Loading => Ok(None),
        }
    }

    /// Installs a settled image without a source load. Capacity pressure may leave it uncached.
    pub(super) fn publish_written(&self, key: FrameKey, bytes: &Arc<FrameBytes>) {
        let len = key.byte_len();
        if len > self.budget.capacity {
            return;
        }
        let ledger = key.extent_range().map(|_| self.read_ledger());
        if ledger
            .as_ref()
            .is_some_and(|ledger| ledger.check_key(key).is_err())
        {
            return;
        }
        let target = self.shard(key.address());
        if target.lock().publish_written(key, bytes, target.counters) {
            return;
        }
        for shard in self.other_shards(key.address()) {
            shard.lock().reclaim(len, shard.counters);
            if self.budget.has_room(len)
                && target.lock().publish_written(key, bytes, target.counters)
            {
                return;
            }
        }
    }

    fn other_shards(&self, address: FrameAddress) -> impl Iterator<Item = super::ShardAccess<'_>> {
        let target = address.shard_index();
        (1..super::SHARD_COUNT)
            .map(move |offset| self.shard_at((target + offset) % super::SHARD_COUNT))
    }
}
