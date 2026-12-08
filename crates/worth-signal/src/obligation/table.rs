//! A table of obligation records, with plain-data export and validated
//! hydration.

use std::collections::{BTreeMap, BTreeSet};

use crate::obligation::policy::{AsyncPolicy, ObligationId, WaiterId};
use crate::obligation::record::{Command, Event, Phase, Record, Serving};
use crate::time::Tick;
use crate::Error;

// v2-guard: plain-data
/// One obligation's record as plain data, for persistence or transfer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObligationParts {
    pub obligation: ObligationId,
    pub policy: AsyncPolicy,
    pub phase: Phase,
    pub next_attempt: u64,
    pub waiters: Vec<WaiterId>,
    pub published: bool,
    pub stale_since: Option<Tick>,
    pub rerun: bool,
}

/// Every obligation of one host, each advanced only by its own events.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ObligationTable {
    records: BTreeMap<ObligationId, Record>,
}

impl ObligationTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, obligation: ObligationId, policy: AsyncPolicy) -> Result<(), Error> {
        if self.records.contains_key(&obligation) {
            return Err(Error::DuplicateObligation {
                obligation: obligation.get(),
            });
        }
        self.records.insert(obligation, Record::new(policy));
        Ok(())
    }

    /// Removes the obligation, aborting its running attempt, if any.
    pub fn remove(&mut self, obligation: ObligationId) -> Result<Vec<Command>, Error> {
        let record = self
            .records
            .remove(&obligation)
            .ok_or(Error::UnknownObligation {
                obligation: obligation.get(),
            })?;
        Ok(match record.phase {
            Phase::Running { attempt, .. } => vec![Command::Abort { attempt }],
            _ => Vec::new(),
        })
    }

    /// Applies `event` at `now` and returns what the host must do. A refused
    /// event leaves the record unchanged.
    pub fn apply(
        &mut self,
        obligation: ObligationId,
        event: Event,
        now: Tick,
    ) -> Result<Vec<Command>, Error> {
        let record = self.record(obligation)?;
        let (next, commands) = record.step(event, now)?;
        debug_assert!(
            next.is_consistent(),
            "a transition left an inconsistent record"
        );
        self.records.insert(obligation, next);
        Ok(commands)
    }

    pub fn phase(&self, obligation: ObligationId) -> Result<Phase, Error> {
        Ok(self.record(obligation)?.phase)
    }

    pub fn waiters(&self, obligation: ObligationId) -> Result<Vec<WaiterId>, Error> {
        Ok(self.record(obligation)?.waiters.iter().copied().collect())
    }

    /// What a reader of the obligation may be served at `now`.
    pub fn serving(&self, obligation: ObligationId, now: Tick) -> Result<Serving, Error> {
        Ok(self.record(obligation)?.serving(now))
    }

    /// The earliest tick at which some obligation wants [`Event::Elapse`].
    pub fn next_wake(&self) -> Option<(Tick, ObligationId)> {
        self.records
            .iter()
            .filter_map(|(id, record)| record.wake().map(|tick| (tick, *id)))
            .min()
    }

    pub fn export(&self) -> Vec<ObligationParts> {
        self.records
            .iter()
            .map(|(obligation, record)| ObligationParts {
                obligation: *obligation,
                policy: record.policy,
                phase: record.phase,
                next_attempt: record.next_attempt,
                waiters: record.waiters.iter().copied().collect(),
                published: record.published,
                stale_since: record.stale_since,
                rerun: record.rerun,
            })
            .collect()
    }

    /// A table from exported records, refusing duplicates and any record
    /// no sequence of transitions could have produced.
    pub fn hydrate(parts: Vec<ObligationParts>) -> Result<Self, Error> {
        let mut records = BTreeMap::new();
        for part in parts {
            let waiters: BTreeSet<WaiterId> = part.waiters.iter().copied().collect();
            let record = Record {
                policy: part.policy,
                phase: part.phase,
                next_attempt: part.next_attempt,
                waiters,
                published: part.published,
                stale_since: part.stale_since,
                rerun: part.rerun,
            };
            let id = part.obligation.get();
            if record.waiters.len() != part.waiters.len() || !record.is_consistent() {
                return Err(Error::InvalidRecord { obligation: id });
            }
            if records.insert(part.obligation, record).is_some() {
                return Err(Error::DuplicateObligation { obligation: id });
            }
        }
        Ok(Self { records })
    }

    fn record(&self, obligation: ObligationId) -> Result<&Record, Error> {
        self.records
            .get(&obligation)
            .ok_or(Error::UnknownObligation {
                obligation: obligation.get(),
            })
    }
}
