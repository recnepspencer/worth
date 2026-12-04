/// Retained cache status; it does not assert current authorization or Source availability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedIndexLifecycle {
    Created,
    Ready,
    Evicted,
    Rebuilding,
    Failed,
    Disposed,
}
