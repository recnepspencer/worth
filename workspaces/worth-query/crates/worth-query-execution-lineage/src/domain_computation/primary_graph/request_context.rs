//! Request context for a retained selection.

/// How the live selected snapshot entered this operation. This is selection
/// provenance, not a promise that its head remains latest during execution.
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectedQueryOrigin {
    current_at_selection: bool,
}

impl SelectedQueryOrigin {
    pub const fn current_at_selection() -> Self {
        Self {
            current_at_selection: true,
        }
    }

    pub const fn is_current(self) -> bool {
        self.current_at_selection
    }
}

pub mod operation_scope_binding;

mod query_controls;
pub use query_controls::WorthQueryProductQueryControls;

mod selected_basis;
pub use selected_basis::SelectedRequestBasis;
