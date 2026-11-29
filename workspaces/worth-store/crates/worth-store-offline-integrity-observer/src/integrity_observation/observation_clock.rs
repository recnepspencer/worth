use std::time::Instant;

#[expect(
    clippy::disallowed_methods,
    reason = "C.9 keeps the independent observer free of Execution dependencies while enforcing local elapsed bounds"
)]
pub(super) fn monotonic_now() -> Instant {
    Instant::now()
}
