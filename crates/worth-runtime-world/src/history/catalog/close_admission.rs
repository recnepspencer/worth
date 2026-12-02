//! Exact retained history custody for an extracted product head.
use super::*;
impl CompositeHistoryCatalog {
    pub(crate) fn try_retain_head_for_close(
        &self,
        snapshot: &crate::branch::ProductBranchReferenceSnapshot,
    ) -> Result<Arc<OnceLock<CompositeHistoryCatalogEntry>>, ()> {
        let state = self.state.try_lock().map_err(|_| ())?;
        let slot = state.entries.get(snapshot.selected_commit()).ok_or(())?;
        let entry = slot.get().ok_or(())?;
        let exact = std::ptr::eq(entry.commit(), snapshot.commit())
            && entry.pins.matches_basis(snapshot.basis());
        let navigated = snapshot.commit().matches_navigated_entry(entry.commit())
            && entry.pins.matches_basis(entry.commit().basis());
        if !exact && !navigated {
            return Err(());
        }
        Ok(Arc::clone(slot))
    }
}
