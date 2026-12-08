//! Physical recovery owns the Directory's WAL before it returns a serving handoff.
use crate::cold_source::test_store;
use std::{path::Path, sync::Arc};
use worth_store::physical_runtime::{PhysicalOpenMode, PhysicalStore, ServingPhysicalRuntime};

pub(super) fn reopen_store(root: &Path) -> Arc<ServingPhysicalRuntime> {
    let (media, request) = test_store::initialization(root);
    let opened = PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::OpenExisting)
        .unwrap_or_else(|failure| panic!("Directory physical recovery refused: {failure:?}"));
    Arc::new(opened.runtime)
}
