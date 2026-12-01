//! Host policy for Runtime World's native component fixture calls.

use worth_execution::{CancellationSource, SerialMemoryBudget, SerialRequest};

pub(crate) fn serial_request() -> SerialRequest {
    serial_request_within(None)
}

/// A request whose memory budget is `bytes`, for a refusal that needs a limit.
pub(crate) fn serial_request_within(bytes: Option<u64>) -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(bytes),
        CancellationSource::new().token(),
        None,
    )
}
