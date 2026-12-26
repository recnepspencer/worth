//! Immutable Home retry settings. A policy edit appends a new version
//! in the first enqueue using it. An unspecified edit keeps the installed one.
use super::IdempotencyKey;
use crate::rows::{cell, policy_key, LoggedWrite, RowSpace};
use crate::Error;
use std::time::Duration;
use worth_id::{Derivation, Domain};
use worth_value::{Timestamp, Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectRetry {
    base: u64,
    pub(super) cap: u64,
    pub(crate) sends: u32,
    pub(crate) probes: u32,
    pub(crate) lease: u64,
    pub(crate) max_runtime: u64,
}
impl Default for EffectRetry {
    fn default() -> Self {
        Self {
            base: 250_000,
            cap: 60_000_000,
            sends: 5,
            probes: 32,
            lease: 30_000_000,
            max_runtime: 1_800_000_000,
        }
    }
}
pub fn deadline(now: u64, delta: u64) -> Result<u64, Error> {
    now.checked_add(delta)
        .filter(|v| i64::try_from(*v).is_ok())
        .ok_or(Error::Schema("effect deadline overflow"))
}
/// A positive span in whole microseconds that fits a timestamp's range.
fn micros(value: Duration) -> Result<u64, Error> {
    Timestamp::whole_micros(value)
        .ok()
        .filter(|micros| *micros > 0 && i64::try_from(*micros).is_ok())
        .ok_or(Error::Schema("invalid effect duration"))
}
impl EffectRetry {
    pub fn new(
        base: Duration,
        cap: Duration,
        sends: u32,
        probes: u32,
        lease: Duration,
        max_runtime: Duration,
    ) -> Result<Self, Error> {
        if base > cap || lease > max_runtime || sends == 0 || probes == 0 {
            return Err(Error::Schema("invalid effect retry bounds"));
        }
        Ok(Self {
            base: micros(base)?,
            cap: micros(cap)?,
            sends,
            probes,
            lease: micros(lease)?,
            max_runtime: micros(max_runtime)?,
        })
    }
    /// Length of one dispatch lease, in microseconds.
    pub fn lease(self) -> u64 {
        self.lease
    }

    /// Maximum duration of a claim, including renewals, in microseconds.
    pub fn max_runtime(self) -> u64 {
        self.max_runtime
    }

    /// Check both possible scheduling horizons against the authority clock.
    pub fn validate_at(self, now: worth_value::Timestamp) -> Result<(), Error> {
        let micros = u64::try_from(now.unix_micros()).unwrap_or(0);
        deadline(micros, self.cap.max(self.max_runtime)).map(drop)
    }
    pub(crate) fn delay(self, key: &IdempotencyKey, generation: u64, probe: bool, n: u32) -> u64 {
        let digest = Derivation::new(Domain::Effect)
            .fixed(b"retry\0")
            .fixed(&key.home.to_bytes())
            .fixed(&key.destination.to_le_bytes())
            .fixed(&key.operation.to_le_bytes())
            .fixed(&key.payload_digest)
            .fixed(&generation.to_le_bytes())
            .fixed(&[u8::from(probe)])
            .fixed(&n.to_le_bytes())
            .finish();
        let [a, b, c, d, e, f, g, h, ..] = digest;
        crate::kernel::retry_delay(
            self.base,
            self.cap,
            n,
            u64::from_le_bytes([a, b, c, d, e, f, g, h]),
        )
    }
    pub fn load(rows: &RowSpace, revision: u64) -> Result<Self, Error> {
        let row = rows
            .get(&policy_key(revision))?
            .ok_or(Error::Corrupt("missing effect policy version"))?;
        let Some(
            [Value::UInt(base), Value::UInt(cap), Value::UInt(sends), Value::UInt(probes), Value::UInt(lease), Value::UInt(runtime)],
        ) = row.cell().inline()
        else {
            return Err(Error::Corrupt("effect retry policy"));
        };
        Self::new(
            Duration::from_micros(*base),
            Duration::from_micros(*cap),
            u32::try_from(*sends).map_err(|_| Error::Corrupt("send budget"))?,
            u32::try_from(*probes).map_err(|_| Error::Corrupt("probe budget"))?,
            Duration::from_micros(*lease),
            Duration::from_micros(*runtime),
        )
    }
    pub fn install(
        rows: &RowSpace,
        requested: Option<Self>,
        writes: &mut Vec<LoggedWrite>,
        now: worth_value::Timestamp,
    ) -> Result<(), Error> {
        let policy = requested.unwrap_or_default();
        let rev = if let Some(active) = rows.get(&policy_key(0))? {
            let Some([Value::UInt(rev)]) = active.cell().inline() else {
                return Err(Error::Corrupt("effect policy revision"));
            };
            let current = Self::load(rows, *rev)?;
            if requested.is_none() || policy == current {
                return current.validate_at(now);
            }
            rev.checked_add(1)
                .ok_or(Error::Schema("effect policy overflow"))?
        } else {
            1
        };
        policy.validate_at(now)?;
        let values = [
            policy.base,
            policy.cap,
            u64::from(policy.sends),
            u64::from(policy.probes),
            policy.lease,
            policy.max_runtime,
        ];
        writes.push(LoggedWrite::authored(
            policy_key(0),
            Some(cell(vec![Value::UInt(rev)])),
        ));
        writes.push(LoggedWrite::authored(
            policy_key(rev),
            Some(cell(values.into_iter().map(Value::UInt).collect())),
        ));
        writes.sort_by_key(|w| w.key);
        Ok(())
    }
}
