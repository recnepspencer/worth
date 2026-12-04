//! Explicit bounded reclamation after terminal owner handoff and signed expiry.

use super::{MessageKey, WorthQueryInboundCustody};
use crate::domain_computation::application_aftermath::dispatch_journal::QueryInboundMessageKey;
use worth_query_execution_contracts::facade::ExternalEffectCorrelationIdentity;
use worth_runtime_world::facade::CompositeCommitIdentity;

/// Exact accepted-custody count and bytes released by one bounded cleanup.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryInboundCleanupReport {
    reclaimed: u64,
    released_bytes: u64,
}

impl WorthQueryInboundCleanupReport {
    pub const fn reclaimed(&self) -> u64 {
        self.reclaimed
    }

    pub const fn released_bytes(&self) -> u64 {
        self.released_bytes
    }

    pub fn combine(self, other: Self) -> Self {
        Self {
            reclaimed: self.reclaimed.saturating_add(other.reclaimed),
            released_bytes: self.released_bytes.saturating_add(other.released_bytes),
        }
    }
}

/// An exact message selected from elapsed, settled inbound custody.
pub struct ExpiredInboundMessage {
    key: QueryInboundMessageKey,
    correlation: ExternalEffectCorrelationIdentity,
}

impl ExpiredInboundMessage {
    pub fn key(&self) -> &QueryInboundMessageKey {
        &self.key
    }

    pub fn correlation(&self) -> &ExternalEffectCorrelationIdentity {
        &self.correlation
    }
}

impl WorthQueryInboundCustody {
    pub fn elapsed_message(&self, key: QueryInboundMessageKey) -> Option<ExpiredInboundMessage> {
        let message = MessageKey::from_recorded(&key);
        let (expiry, correlation) =
            if let Some(compact) = self.compact_terminal_messages.get(&message) {
                (compact.expiry?, compact.correlation)
            } else {
                let entry = self.by_message.get(&message)?;
                if entry.terminal_release_pending || !entry.terminal.as_ref()?.delivery_settled() {
                    return None;
                }
                (
                    entry.expiry?,
                    *entry.accepted.owner().record().correlation(),
                )
            };
        (expiry.0 <= self.clock.now_on_timeline()?)
            .then_some(ExpiredInboundMessage { key, correlation })
    }

    pub fn recorded_message_for_correlation(
        &self,
        correlation: &ExternalEffectCorrelationIdentity,
    ) -> Option<QueryInboundMessageKey> {
        Some(self.by_correlation.get(correlation)?.recorded())
    }
    /// Compact signed meaning is independently bounded by its admitted slot.
    /// The transport terminal has no signed expiry, so only this slot turns over.
    pub fn eligible_expired_compact_terminals(
        &self,
        operation: &str,
        maximum_work: usize,
    ) -> Vec<(
        QueryInboundMessageKey,
        ExternalEffectCorrelationIdentity,
        CompositeCommitIdentity,
        Option<CompositeCommitIdentity>,
    )> {
        let mut selected = Vec::new();
        if maximum_work == 0 {
            return selected;
        }
        let Some(by_expiry) = self.compact_terminal_expiry.get(operation) else {
            return selected;
        };
        let Some(now) = self.clock.now_on_timeline() else {
            return selected;
        };
        for (_, messages) in by_expiry.range(..=(now, u64::MAX)) {
            for message in messages {
                let Some(compact) = self.compact_terminal_messages.get(message) else {
                    continue;
                };
                selected.push((
                    message.recorded(),
                    compact.correlation,
                    compact.original_world.clone(),
                    compact.completion_world.clone(),
                ));
                if selected.len() == maximum_work {
                    return selected;
                }
            }
        }
        selected
    }

    /// Reclaim only expired meaning matched to its retained terminal disposition.
    pub fn cleanup_compact_exact(
        &mut self,
        operation: &str,
        selected: &[(
            QueryInboundMessageKey,
            ExternalEffectCorrelationIdentity,
            CompositeCommitIdentity,
            Option<CompositeCommitIdentity>,
        )],
    ) -> WorthQueryInboundCleanupReport {
        let mut report = WorthQueryInboundCleanupReport::default();
        let Some(now) = self.clock.now_on_timeline() else {
            return report;
        };
        for (key, correlation, original, completion) in selected {
            let message = MessageKey::from_recorded(key);
            let Some(compact) = self.compact_terminal_messages.get(&message) else {
                continue;
            };
            let Some(expiry) = compact.expiry else {
                continue;
            };
            if &compact.correlation != correlation
                || compact.operation != operation
                || expiry.0 > now
                || &compact.original_world != original
                || &compact.completion_world != completion
            {
                continue;
            }
            let Some(usage) = self.usage_by_operation.get_mut(operation) else {
                continue;
            };
            let Some(charge) = remaining_charge(usage, compact.charged_bytes) else {
                continue;
            };
            if !remove_expiry(
                &mut self.compact_terminal_expiry,
                operation,
                expiry,
                &message,
            ) {
                continue;
            }
            usage.count = charge.0;
            usage.bytes = charge.1;
            if let Some(compact) = self.compact_terminal_messages.remove(&message) {
                report.reclaimed += 1;
                report.released_bytes += compact.charged_bytes;
            }
            if self.by_correlation.get(correlation) == Some(&message) {
                self.by_correlation.remove(correlation);
            }
        }
        report
    }

    /// The expiry index contains only World-performed terminals whose original
    /// dispatch lease has been handed to canonical history and whose delivery
    /// obligation is settled. Pending and unpublished work never enters it.
    pub fn eligible_expired_terminal_correlations(
        &self,
        operation: &str,
        maximum_work: usize,
    ) -> Vec<ExternalEffectCorrelationIdentity> {
        let mut correlations = Vec::new();
        if maximum_work == 0 {
            return correlations;
        }
        let Some(by_expiry) = self.terminal_expiry.get(operation) else {
            return correlations;
        };
        let Some(now) = self.clock.now_on_timeline() else {
            return correlations;
        };
        for (_, messages) in by_expiry.range(..=(now, u64::MAX)) {
            for message in messages {
                let Some(entry) = self.by_message.get(message) else {
                    continue;
                };
                correlations.push(*entry.accepted.owner().record().correlation());
                if correlations.len() == maximum_work {
                    return correlations;
                }
            }
        }
        correlations
    }

    /// Remove exactly the terminals independently revalidated by the provider.
    /// A concurrent cleanup may have removed one already; that is harmless.
    pub fn cleanup_completed_exact(
        &mut self,
        operation: &str,
        correlations: &[ExternalEffectCorrelationIdentity],
    ) -> WorthQueryInboundCleanupReport {
        let mut report = WorthQueryInboundCleanupReport::default();
        let Some(now) = self.clock.now_on_timeline() else {
            return report;
        };
        for correlation in correlations {
            let Some(message) = self.by_correlation.get(correlation).cloned() else {
                continue;
            };
            let Some(entry) = self.by_message.get(&message) else {
                continue;
            };
            let Some(expiry) = entry.expiry else {
                continue;
            };
            if entry.accepted.operation() != operation
                || expiry.0 > now
                || entry.terminal_release_pending
                || !entry
                    .terminal
                    .as_ref()
                    .is_some_and(|terminal| terminal.delivery_settled())
            {
                continue;
            }
            let Some(usage) = self.usage_by_operation.get_mut(operation) else {
                continue;
            };
            let Some(charge) = remaining_charge(usage, entry.charged_bytes) else {
                continue;
            };
            if !remove_expiry(&mut self.terminal_expiry, operation, expiry, &message) {
                continue;
            }
            usage.count = charge.0;
            usage.bytes = charge.1;
            self.by_correlation.remove(correlation);
            if let Some(entry) = self.by_message.remove(&message) {
                report.reclaimed += 1;
                report.released_bytes += entry.charged_bytes;
                let durable = entry
                    .accepted
                    .owner()
                    .committed_product_publication()
                    .product_branch()
                    .owner_identity()
                    .durable()
                    .is_some();
                if durable && let Some(terminal) = entry.terminal {
                    self.retired_message_terminals.push(terminal);
                }
            }
        }
        report
    }
}

fn remaining_charge(usage: &super::Usage, bytes: u64) -> Option<(u64, u64)> {
    Some((usage.count.checked_sub(1)?, usage.bytes.checked_sub(bytes)?))
}

fn remove_expiry(
    index: &mut super::TerminalExpiryIndex,
    operation: &str,
    expiry: (std::time::Instant, u64),
    message: &MessageKey,
) -> bool {
    let Some(by_expiry) = index.get_mut(operation) else {
        return false;
    };
    let Some(messages) = by_expiry.get_mut(&expiry) else {
        return false;
    };
    if !messages.remove(message) {
        return false;
    }
    if messages.is_empty() {
        by_expiry.remove(&expiry);
    }
    if by_expiry.is_empty() {
        index.remove(operation);
    }
    true
}
