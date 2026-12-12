//! Obligations as plain data: exported for persistence or transfer, and
//! restored only after the record is shown to be one some sequence of
//! transitions could have produced.

use std::collections::BTreeSet;

use super::{Command, ObligationParts, ObligationTable, Phase, RetryLimit, Supersede};
use crate::graph::obligation::record::Record;
use crate::graph::NodeId;
use crate::Error;

impl<V: Clone> ObligationTable<V> {
    /// Every obligation in node order, naming nodes through `id_of`.
    pub(in crate::graph) fn export(
        &self,
        id_of: impl Fn(usize) -> NodeId,
    ) -> Vec<ObligationParts<V>> {
        self.entries
            .iter()
            .map(|entry| {
                let Ok((_, obligation)) = entry;
                let record = &obligation.record;
                ObligationParts {
                    node: obligation.id,
                    issued: obligation.issued.clone(),
                    phase: record.phase,
                    next_attempt: record.next_attempt,
                    waiters: record.waiters.iter().map(|w| id_of(*w)).collect(),
                    request: obligation.request.clone(),
                    result: obligation.result.clone(),
                    stale_since: record.stale_since,
                    rerun: record.rerun,
                    deferred: record.deferred,
                }
            })
            .collect()
    }

    /// The most attempts a hydrated record may have issued. Far below
    /// `u64::MAX`, so a restored obligation can never run out of attempt
    /// ids however many attempts it starts after.
    const HYDRATION_ATTEMPT_CEILING: u64 = u64::MAX / 2;

    /// The record `part` describes under its node's policy, refused if no
    /// sequence of transitions could have produced it or it has issued
    /// more than [`Self::HYDRATION_ATTEMPT_CEILING`] attempts.
    pub(in crate::graph) fn restored<E>(
        &self,
        part: &ObligationParts<V>,
    ) -> Result<Record, Error<E>> {
        let node = part.node;
        let obligation = self.get(node.index()).ok_or(Error::NotAsync { node })?;
        let waiters: BTreeSet<usize> = part.waiters.iter().map(|w| w.index()).collect();
        let record = Record {
            policy: obligation.record.policy,
            phase: part.phase,
            next_attempt: part.next_attempt,
            published: part.result.is_some(),
            stale_since: part.stale_since,
            rerun: part.rerun,
            deferred: part.deferred,
            waiters,
        };
        let starts_need_request = part.request.is_some() || record.waiters.is_empty();
        let issued = match (&part.issued, part.phase) {
            (Some(token), Phase::Running { attempt, .. }) => {
                token.node == node && token.attempt == attempt
            }
            (None, Phase::Running { .. }) | (Some(_), _) => false,
            (None, _) => true,
        };
        if !issued
            || part.next_attempt > Self::HYDRATION_ATTEMPT_CEILING
            || record.waiters.len() != part.waiters.len()
            || record.waiters.contains(&node.index())
            || !starts_need_request
            || !record.is_consistent(false)
        {
            return Err(Error::InvalidRecord { node });
        }
        Ok(record)
    }

    /// Replaces the obligation of `part`'s node with `record` and the
    /// request and result `part` carries.
    pub(crate) fn restore(&mut self, part: ObligationParts<V>, record: Record) {
        let node = part.node.index();
        let new = record.waiters.clone();
        let Some(old) = self.update(node, |obligation| {
            obligation.issued = part.issued;
            obligation.pending_refresh = false;
            obligation.needs_validation = true;
            obligation.request = part.request;
            obligation.result = part.result;
            std::mem::replace(&mut obligation.record, record)
        }) else {
            return;
        };
        // Commands not yet reported were for attempts the record forgot.
        let id = part.node;
        self.outbox.retain(|command| match command {
            Command::Start { node, .. } | Command::Cancel { node, .. } => *node != id,
        });
        for waiter in old.waiters {
            self.forget(waiter, node);
        }
        self.track(node);
        for waiter in new {
            self.await_on(waiter, node);
        }
    }
}

impl Record {
    /// Whether the record could have come from transitions: each phase's
    /// own shape, enough attempts issued for it, nobody waiting on a record owed a start, a current result only
    /// while ready, and a rerun only of a stale result.
    pub(crate) fn is_consistent(&self, reconciling: bool) -> bool {
        // A removed reader's slot is gone immediately. Its replacement
        // can still be discovered in this settlement.
        let demanded = reconciling || !self.waiters.is_empty();
        let limit = self.policy.retry.limit;
        let next = self.next_attempt;
        let issued = |count: u32| next >= u64::from(count);
        let phase_ok = match self.phase {
            Phase::Idle => !self.published && next == 0,
            Phase::Running {
                attempt,
                try_number,
                deadline,
            } => {
                // The running attempt is always the last one issued.
                attempt.get().checked_add(1) == Some(next)
                    && issued(try_number)
                    && try_number > 0
                    && limit.permits_retry(try_number - 1)
                    && deadline.is_some() == self.policy.timeout.is_some()
                    && demanded
            }
            Phase::Backoff { failed, .. } => {
                failed > 0 && limit.permits_retry(failed) && issued(failed) && demanded
            }
            Phase::Ready => self.published && issued(1),
            Phase::Failed { tries } => {
                matches!(limit, RetryLimit::Attempts(n) if tries == n.get()) && issued(tries)
            }
            Phase::Cancelled => issued(1),
        };
        let rerun_ok = !self.rerun
            || (self.running().is_some()
                && self.policy.supersede == Supersede::AfterCurrent
                && self.stale_since.is_some());
        let deferred_ok = !self.deferred
            || (!self.rerun
                && match self.phase {
                    Phase::Idle => true,
                    Phase::Running { .. } => {
                        self.policy.supersede == Supersede::AfterCurrent
                            && self.stale_since.is_some()
                    }
                    Phase::Ready | Phase::Cancelled => self.stale_since.is_some(),
                    Phase::Failed { .. } | Phase::Backoff { .. } => false,
                });
        let current_only_ready =
            !self.published || self.stale_since.is_some() || self.phase == Phase::Ready;
        phase_ok
            && deferred_ok
            && rerun_ok
            && current_only_ready
            && !(self.needs_start() && !self.waiters.is_empty())
            && (self.stale_since.is_none() || next > 0)
    }
}
