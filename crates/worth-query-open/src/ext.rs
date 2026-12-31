//! Opening and recovery error inspection helpers on `worth_query_host::Error`.

use worth_home::PrefixReport;
use worth_id::{BranchId, HomeId};
use worth_query_host::Error;
use worth_query_runtime::{error_foreign_home, error_inner, error_revoked_later, ErrorInner};
use worth_store::RecoveryPoint;

/// Opening and recovery inspection on [`worth_query_host::Error`].
// v2-guard: law-trait
pub trait OpenErrorExt {
    /// When restore stopped because later archive records withdrew authority,
    /// returns the inspected prefix report.
    fn revoked_later(&self) -> Option<&PrefixReport>;

    /// When a restore stopped at a speculative cut, returns the cut point and
    /// any active gesture branch.
    fn speculative_cut(&self) -> Option<(&RecoveryPoint, Option<BranchId>)>;

    /// When an operation received a handle from a different home, returns
    /// the foreign home id.
    fn foreign_home(&self) -> Option<HomeId>;
}

impl OpenErrorExt for Error {
    fn revoked_later(&self) -> Option<&PrefixReport> {
        error_revoked_later(self)
    }

    fn speculative_cut(&self) -> Option<(&RecoveryPoint, Option<BranchId>)> {
        if let ErrorInner::SpeculativeCut { point, gesture } = error_inner(self) {
            Some((point, *gesture))
        } else {
            None
        }
    }

    fn foreign_home(&self) -> Option<HomeId> {
        error_foreign_home(self)
    }
}
