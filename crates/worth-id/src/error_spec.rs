//! What a consumer may rely on about a refusal, independent of its message.

/// The stable, machine-readable facts of one refusal variant. Every
/// package error that crosses a public boundary maps each of its variants
/// to one of these through an exhaustive `spec()` table.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorSpec {
    /// A stable SCREAMING_SNAKE identifier, unique within its error type.
    pub code: &'static str,
    /// Whether resubmitting the identical request could succeed once a
    /// transient condition clears, without the caller changing anything.
    pub retryable: bool,
    /// Whether returning this variant, payload included, to a
    /// principal-bound caller is S8-safe: it cannot distinguish two worlds
    /// that differ only in what that principal may not observe.
    pub s8_oracle_safe: bool,
    /// The HTTP status a transport reports this refusal with.
    pub http_status: u16,
    /// One consumer-facing sentence on how to proceed.
    pub fix_hint: &'static str,
}
