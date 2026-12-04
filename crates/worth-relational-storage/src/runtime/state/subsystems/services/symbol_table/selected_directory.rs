//! Isolated dictionary controls share the actual admitted immutable directory.
use super::*;
use crate::durability::medium::NativeSourceMemberState;
use crate::storage::data::symbol_page_roster::SymbolPageRoster;
use worth_execution::ExecutionRequest;

impl RuntimeSymbolTable {
    pub fn from_selected_directory_for_request(
        &self,
        roster: SymbolPageRoster<'_>,
        physical: NativeSourceMemberState,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, ColdSymbolDirectoryDenial> {
        crate::execution::request_custody::check_request(request)
            .map_err(ColdSymbolDirectoryDenial::Request)?;
        let bytes = Self::backing_bytes().ok_or(ColdSymbolDirectoryDenial::Request(
            crate::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow,
        ))?;
        let memory = request
            .reserve_retained_memory(bytes)
            .map_err(|cause| ColdSymbolDirectoryDenial::Request(cause.into()))?;
        // The resident persistent roots share their intrinsic nodes. No mutable
        // page ledger or size-dependent directory is copied from the live table.
        let mut state = self.read_state(Clone::clone);
        state
            .interner
            .reserve_frontier(roster.frontier)
            .map_err(ColdSymbolDirectoryDenial::Invalid)?;
        let pages =
            crate::storage::data::symbol_residency::RuntimeSymbolResidency::from_selected_directory(
                roster, physical, request,
            )
            .map_err(ColdSymbolDirectoryDenial::Request)?;
        Ok(Self::new(state, Some(pages), memory))
    }
}
