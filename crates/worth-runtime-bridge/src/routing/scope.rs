#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct RouteScope {
    omit_record_entries: bool,
}

impl RouteScope {
    pub(crate) fn begin() -> Self {
        Self::default()
    }

    pub(crate) fn for_standard_delivery(mut self, record_route_artifacts: bool) -> Self {
        self.omit_record_entries = !record_route_artifacts;
        self
    }

    pub(crate) fn omit_record_entries(&self) -> bool {
        self.omit_record_entries
    }
}
