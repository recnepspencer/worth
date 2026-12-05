//! Owned views of every tab, captured through public facades only. A view
//! holds no Home borrow and no snapshot pin once its capture returns.
pub mod auth;
pub mod branches;
pub mod data;
pub mod indexes;
pub mod ledger;
pub mod storage;
pub mod transactions;

use worth_query_host::facade::branches::{BranchCapabilitySummary, BranchDenial};
use worth_query_host::facade::diagnostics::SchemaCatalog;
use worth_query_host::{Home, InstallableProgram, Session};

pub use auth::AuthView;
pub use branches::BranchesView;
pub use data::{field_value_text, row_matches_filter, DataView, EntityProbe};
pub use indexes::{ClosureRow, IndexRow, IndexesView, SignalDiagnosticsView};
pub use ledger::{AuthorizationWork, LedgerRow};
pub use storage::{JournalRow, JournalView, StorageView};
pub use transactions::{TransactionFilter, TransactionRow, Waterfall, WaterfallEntry};

use crate::state::Selection;

/// Everything the tabs draw, captured for one principal at one refresh.
#[derive(Clone, Debug)]
pub struct Captured {
    pub schema: SchemaCatalog,
    pub data: DataView,
    pub branches: BranchesView,
    pub indexes: IndexesView,
    pub auth: AuthView,
    pub storage: StorageView,
    /// Capture steps that were refused, shown rather than hidden.
    pub errors: Vec<String>,
}

impl Captured {
    /// Whether the session could read the whole product when captured.
    pub fn whole_product(&self) -> bool {
        matches!(self.branches, BranchesView::Shown(_))
    }
}

pub(crate) fn capture<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    selection: &mut Selection,
    capabilities: Result<BranchCapabilitySummary, BranchDenial>,
    waterfall: &Waterfall,
) -> Captured {
    let whole_product = capabilities.as_ref().is_ok_and(|caps| caps.can_read_branches());
    let schema = home.diagnostics().schema_catalog();
    let data = data::capture(session, &schema, selection);
    let branches = match whole_product {
        true => branches::capture(home, session, selection),
        false => BranchesView::withheld(),
    };
    let observed = whole_product.then(|| waterfall.authorization_work());
    Captured {
        indexes: indexes::capture(home, &schema, waterfall, whole_product),
        auth: auth::capture(session, &schema, capabilities, observed),
        storage: storage::capture(home, session, selection, whole_product),
        schema,
        data,
        branches,
        errors: Vec::new(),
    }
}
