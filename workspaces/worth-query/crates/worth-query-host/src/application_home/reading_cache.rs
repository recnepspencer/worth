//! Page storage for admitted Signal readings on Directory branch occurrences.
use super::runtime::{DirectoryHome, WorthQueryApplicationHome};
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::primary_graph::{
    OverlayEntryKey, SignalOverlayPage, WorthQuerySignalReadingCache, WorthQuerySignalReadingPage,
};

pub(crate) struct DirectoryReadingCache<'a>(Option<&'a DirectoryHome>);

impl<'a> DirectoryReadingCache<'a> {
    pub(crate) fn for_home<S, P>(home: Option<&'a WorthQueryApplicationHome<S, P>>) -> Self {
        Self(home.and_then(|home| home.directory.as_deref()))
    }
}

impl WorthQuerySignalReadingCache for DirectoryReadingCache<'_> {
    fn inspect(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        inspect: &mut dyn FnMut(SignalOverlayPage<'_>),
    ) {
        if let Some(overlay) = self
            .0
            .and_then(|home| home.signal_overlay(page.branch(), page.program()?))
            && overlay.schema_version() == page.schema()
        {
            overlay.inspect(page.slot(), page.scope(), execution, |stored| {
                inspect(stored);
                Some(())
            });
        }
    }

    fn persist(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        entries: &[(OverlayEntryKey, &[u8])],
    ) {
        if let Some(overlay) = self
            .0
            .and_then(|home| home.signal_overlay(page.branch(), page.program()?))
            && overlay.schema_version() == page.schema()
        {
            overlay.persist(page.slot(), page.scope(), execution, entries);
        }
    }
}
