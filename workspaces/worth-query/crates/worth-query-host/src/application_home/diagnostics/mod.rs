//! Read-only operator diagnostics of a Home: its installed schema catalog,
//! backing directory, storage health and transaction taps. Holding `&Home` is
//! the authority; nothing here reaches a runtime, a write path or a record
//! value, and no tap event carries a row, key, input or refusal message.

mod catalog;
mod events;
mod refusal;
pub(crate) use refusal::{RefusalFacts, RefusedWrite};
pub use refusal::RefusedTransaction;
mod schema_catalog;
mod settlement;
pub(crate) use settlement::SettledHead;
mod storage_health;
mod tap;

pub use catalog::{
    AbilityPolicyDescriptor, AspectDescriptor, AuthorizationCatalog, CrossContextSummary,
    EdgeUniquenessSummary, EntityDescriptor, FieldDescriptor, FieldMergePolicySummary,
    GraphLawSummary, IndexDescriptor, InvariantDescriptor, OperationContractSummary,
    PrincipalBindingDescriptor, RelationDeletionPolicySummary, RelationDescriptor,
    RelationMergePolicySummary, SchemaCatalog,
};
pub use events::{
    DiagnosticsDenial, TransactionEvent, TransactionEventBatch, TransactionKind,
    TransactionOutcome, TransactionTapConfig, WorkLedgerSummary, MAX_TAP_CAPACITY,
};
pub use storage_health::HomeStorageHealth;
pub use tap::TransactionTapGuard;
pub(crate) use tap::TransactionTapRegistry;

use std::path::Path;
use std::sync::Arc;

use worth_query_execution::facade::application_home_integration::{
    WorthQueryReachabilityClosureState, WorthQueryRetainedStorageDiagnosticsDenial,
};

use super::WorthQueryApplicationHome;
use crate::program::InstallableProgram;

/// Descriptive views of one Home. Every answer is an owned value; the view
/// lends out no runtime, session or write handle.
///
/// ```
/// use worth_query_host::{facade::diagnostics::HomeDiagnostics, InstallableProgram};
/// fn read<P: InstallableProgram>(diagnostics: HomeDiagnostics<'_, P>) {
///     let _ = diagnostics.schema_catalog();
///     let _ = diagnostics.directory_path();
///     let _ = diagnostics.storage_health();
/// }
/// ```
///
/// It reaches neither the Home's runtime nor its sessions:
///
/// ```compile_fail,E0599
/// use worth_query_host::{facade::diagnostics::HomeDiagnostics, InstallableProgram};
/// fn escalate<P: InstallableProgram>(diagnostics: HomeDiagnostics<'_, P>) {
///     let _ = diagnostics.runtime();
/// }
/// ```
///
/// ```compile_fail,E0616
/// use worth_query_host::{facade::diagnostics::HomeDiagnostics, InstallableProgram};
/// fn escalate<P: InstallableProgram>(diagnostics: HomeDiagnostics<'_, P>) {
///     let _ = diagnostics.home;
/// }
/// ```
pub struct HomeDiagnostics<'home, P: InstallableProgram> {
    home: &'home WorthQueryApplicationHome<P::Schema, P>,
}

impl<P: InstallableProgram> WorthQueryApplicationHome<P::Schema, P> {
    /// Read-only diagnostics of this Home.
    pub fn diagnostics(&self) -> HomeDiagnostics<'_, P> {
        HomeDiagnostics { home: self }
    }
}

impl<'home, P: InstallableProgram> HomeDiagnostics<'home, P> {
    /// Signal nodes copied by this Home's branch forks since the owner opened.
    pub fn signal_nodes_copied_on_forks(&self) -> Option<u64> {
        self.home
            .graph_runtime()
            .product_runtime()
            .signal_nodes_copied_on_forks()
    }

    /// The installed schema with its declared laws, contracts, authorization
    /// topology and the program's merge policies, every list sorted.
    pub fn schema_catalog(&self) -> SchemaCatalog {
        let declaration = self
            .home
            .graph_runtime()
            .installed_schema()
            .installed_declaration();
        schema_catalog::project(declaration, &P::merge_policies().describe())
    }

    /// Every declared reachability closure's state at the application branch
    /// head: its pairs and, while its graph exceeds the declared `max_depth`
    /// or `max_pairs`, the limit it exceeds. An over-budget closure's readers
    /// walk the relation live (same answers, counted by
    /// `OperationWorkLedger::authorization_index_fallbacks`); raise the
    /// declared limit to restore it.
    pub fn reachability_closures(
        &self,
    ) -> Result<Vec<WorthQueryReachabilityClosureState>, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        let graph = self.home.graph_runtime();
        graph.reachability_closure_states(&super::fresh_preview_scope(
            graph.runtime_clock().admission_clock(),
        ))
    }

    /// The backing directory of a Directory Home; `None` for a Memory Home.
    pub fn directory_path(&self) -> Option<&'home Path> {
        self.home.directory_path()
    }

    /// Where the Home lives, its media counters, retained storage and live
    /// frontier pins, observed under one internal read-only scope.
    pub fn storage_health(
        &self,
    ) -> Result<HomeStorageHealth, WorthQueryRetainedStorageDiagnosticsDenial> {
        storage_health::capture(self.home)
    }

    /// Opens a transaction tap: every head transition that settles on this
    /// Home while the guard lives is kept in its bounded ring, and with
    /// [`TransactionTapConfig::with_refusals`] every refused write too,
    /// and `on_event` is called on the Home's tap notifier thread, outside
    /// every Host and Query lock, after events arrive. The callback should
    /// only signal the reader; a panic in it is contained.
    pub fn subscribe_transactions(
        &self,
        config: TransactionTapConfig,
        on_event: impl Fn() + Send + Sync + 'static,
    ) -> Result<TransactionTapGuard, DiagnosticsDenial> {
        let taps = &self.home.transaction_taps;
        taps.subscribe(&self.home.owned, config, Arc::new(on_event))
    }

    /// A process-unique number for this Home incarnation. Every open, of a
    /// Memory or a Directory Home, and every reopen draws a fresh one, so a
    /// reader holding state across Homes can tell it now faces another.
    pub fn home_instance_id(&self) -> u64 {
        self.home.owned.instance_id()
    }

    /// How many transaction taps are open on this Home.
    pub fn active_transaction_taps(&self) -> usize {
        self.home.transaction_taps.active_taps()
    }
}
