//! Off-foreground publication of the WAL-first committed backlog.
//!
//! WAL-first commits are acknowledged at the WAL and installed in memory;
//! their roots reach media when the committed chain is published. Without a
//! drainer the commit that crosses the soft bound publishes the backlog
//! inline. A Home's one background drainer instead holds the delegation,
//! publishes the backlog from its own thread at the soft bound, and leaves a
//! commit to publish inline only at the hard bound.
//!
//! Chain publication runs beside commits: it takes the chain atomically,
//! writes and synchronizes outside the root lock, and only advances the
//! durable root. Commits keep installing over the committed root, which the
//! take never changes, and no step refuses an install.
use super::ServingPhysicalRuntime;

/// Why the committed backlog was not published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalCommittedBacklogFailure {
    Shutdown(crate::physical_runtime::ShutdownFenceDenial),
    /// The WAL flush failed before any write: the chain stays queued.
    WalFlush,
    /// A write failed, or an earlier publication had: serving is revoked and
    /// no root may be published over the committed root.
    PublicationStopped,
}

/// The one background drain delegation of a serving runtime. Dropping it
/// restores inline publication at the soft bound.
pub struct CommittedBacklogDrainLease {
    _delegation: crate::physical_runtime::durability::CommittedDrainDelegation,
}

impl std::fmt::Debug for CommittedBacklogDrainLease {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CommittedBacklogDrainLease")
    }
}

impl ServingPhysicalRuntime {
    /// Takes over soft-bound backlog publication for one background drainer.
    /// `None` while another drainer holds it.
    pub fn delegate_committed_backlog_drain(&self) -> Option<CommittedBacklogDrainLease> {
        let parts = self.admit_parts().ok()?;
        parts
            .publication
            .delegate_committed_backlog_drain()
            .map(|delegation| CommittedBacklogDrainLease {
                _delegation: delegation,
            })
    }

    /// Whether the backlog has reached the soft bound a drainer publishes at.
    pub fn committed_backlog_drain_due(&self) -> bool {
        let Ok(parts) = self.admit_parts() else {
            return false;
        };
        parts.publication.committed_backlog_drain_due()
    }

    /// Resident bytes of unpublished WAL-first commits, including any chain
    /// taken by an in-flight publication.
    pub fn committed_backlog_bytes(&self) -> u64 {
        let Ok(parts) = self.admit_parts() else {
            return 0;
        };
        parts.publication.committed_backlog_bytes()
    }

    /// Publishes every unpublished WAL-first commit as one root, beside
    /// commits. Returns whether a root was published.
    pub fn publish_committed_backlog(&self) -> Result<bool, PhysicalCommittedBacklogFailure> {
        let parts = self
            .admit_parts()
            .map_err(PhysicalCommittedBacklogFailure::Shutdown)?;
        parts.publication.publish_committed_backlog()
    }
}
