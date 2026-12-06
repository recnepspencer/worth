//! The synchronous blocking physical executor.
//!
//! Every physical effect runs on its caller's thread. Admission is a bounded
//! fair wait, never a fail-fast refusal: [`IoPermitGate`] queues foreground
//! and background callers and hands the background lane a turn after three
//! consecutive foreground grants, and [`ArtifactSyncLock`] serializes only
//! the effects that change bytes another effect observes. A read and an
//! `fsync` of one artifact share its lock.
//!
//! Two work kinds cross this boundary and they are different types:
//!
//! - [`AdmissibleWork`] has not crossed a commit point. It may be refused
//!   before any effect, for cancellation, shutdown, an expired deadline or a
//!   policy limit.
//! - [`CommittedSettlement`] is minted only when a commit crosses its
//!   linearization point through [`PhysicalExecutor::cross_commit_point`].
//!   Settlement bypasses fairness and shutdown and fails only on a media
//!   fault. Nothing outside this module can construct one:
//!
//! ```compile_fail
//! use worth_store::physical_runtime::executor::CommittedSettlement;
//! let forged = CommittedSettlement { settlement_id: todo!(), _sealed: () };
//! ```
//!
//! Every maintenance pass runs inside a [`MaintenanceScope`], which only
//! [`PhysicalExecutor::enter_maintenance`] grants. Lock order is fixed:
//! `IoPermitGate` before `ArtifactSyncLock`; locking an artifact requires a
//! held permit, so the order is checked by the compiler.
//!
//! Every refusal and fault classifies through one
//! [`RefusalDisposition`] origin.

mod admissible_work;
mod artifact_sync_lock;
mod committed_settlement;
mod maintenance_scope;
mod permit_gate;
mod physical_executor;
mod refusal;

pub use admissible_work::{AdmissibleWork, IoLane};
pub use artifact_sync_lock::{ArtifactId, ArtifactLockGuard, ArtifactSyncLock};
pub use committed_settlement::{CommittedSettlement, SettlementId};
pub use maintenance_scope::{MaintenanceBudget, MaintenanceScope};
pub use permit_gate::{
    HeldIoPermit, IoPermit, IoPermitGate, IoPermitGateLimits, IoPermitGateObservation,
    SettlementPermit,
};
pub use physical_executor::PhysicalExecutor;
pub use refusal::{ExecutorRefusal, MediaFaultError, PhysicalIoError, RefusalDisposition};
