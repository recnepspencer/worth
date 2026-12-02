//! The branch state a recovered navigation installed, as a recorded component.
//!
//! The composing owner records which commit a step selected, not Relational's
//! axes, so on recovery it asks for the exact branch state right after the
//! step from the one it left.
use crate::branch::recorded_basis::{
    RecordedRelationalComponentReference as Recorded, RelationalRecordedComponentRefusal as Refusal,
};
use crate::durability::authority::recovered_runtime::RecoveredRelationalRuntimeAuthority;

impl RecoveredRelationalRuntimeAuthority {
    /// The recorded state of `before`'s branch right after the recovered
    /// navigation that moved it from `before` to `target`'s commit.
    ///
    /// `None` means recovery holds no such navigation: the branch never took
    /// that step. The result is a description only; admit it with
    /// [`Self::admit_recorded_component`].
    pub fn recorded_navigation_successor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before: &Recorded,
        target: &Recorded,
    ) -> Result<Option<Recorded>, Refusal> {
        crate::execution::request_custody::check_request(execution).map_err(Refusal::Request)?;
        self.recovered_roots
            .navigation_successor(execution, before, target)
    }
}
