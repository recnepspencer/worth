//! Project a refusal for the reader of the originating request. Internal
//! diagnostics and typed evidence stay on Error. Transports receive only
//! the public metadata and, where authorized, the declared name and text.
use super::{Error, ErrorInner, RefusalSpec};
use crate::kernel::{collapse, Cause};
use worth_id::RefusalKind;

impl Error {
    /// The sole public representation of an absent or undisclosable result.
    pub const NOT_AVAILABLE: RefusalSpec = RefusalSpec::new(
        "NOT_AVAILABLE",
        RefusalKind::NotFound,
        false,
        true,
        404,
        "Check the resource and its visibility.",
    );

    /// Wire metadata and optional declared refusal for this request's reader.
    /// Never combine this projection with fields from the original error.
    pub fn external_refusal(&self) -> (RefusalSpec, Option<(&str, &str)>) {
        let spec = self.spec();
        let plain = (spec, None);
        let (cause, visible) = if self.is_indeterminate() {
            (Cause::Indeterminate, false)
        } else if let ErrorInner::ProducerRefused(refused) = self.inner() {
            // The cohort checks every author before decoding. No formatter
            // or no reader-bound ruling means there is no releasable text.
            let shown = refused.shown().map(|say| (refused.producer(), say));
            (Cause::Producer((spec, shown)), shown.is_some())
        } else if let ErrorInner::AnswerRefused(answer) = self.inner() {
            let shown = Some((answer.answer(), answer.shown()));
            (Cause::Input((spec, shown)), true)
        } else if spec.kind == RefusalKind::NotFound {
            (Cause::Missing(plain), false)
        } else if matches!(
            self.inner(),
            ErrorInner::Withheld { .. } | ErrorInner::ReleaseUnavailable
        ) {
            (Cause::Withheld(plain), false)
        } else {
            // The exhaustive spec tables certify exactly these fields,
            // never the trusted Display or Debug representation.
            (Cause::Rows(plain), spec.s8_oracle_safe)
        };
        collapse(cause, visible, plain).unwrap_or((Self::NOT_AVAILABLE, None))
    }
}
