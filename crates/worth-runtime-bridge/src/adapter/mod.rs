//! Bridge-owned parent-runtime adapter contracts.

use std::sync::Arc;

use crate::delivery::BridgeDeliveryReceipt;
use crate::error::{BridgeDeliveryErrorKind, BridgeMessageError};
use crate::routing::BridgeSignalInvalidationDelivery;
use crate::snapshot::{TruthSnapshotIdentity, TruthSnapshotReader};
use crate::source::BridgeSourceCapabilitySet;

mod signal_sink;
mod source_materialization;
mod truth_sources;
mod truth_writeback;

pub use signal_sink::{
    InvalidationSink, SignalBridgeSink, SignalBridgeSinkError, SignalBridgeSinkErrorKind,
};
pub use source_materialization::BridgeSourceAdapter;
mod source_failure;
pub use source_failure::{
    BridgeSourceBindingDenial, RelationalBridgeSourceError, RelationalBridgeSourceErrorTag,
};
pub use truth_sources::{
    CommittedPatchSource, RelationalBridgeSource, RelationalCommittedPatchRequest,
    SnapshotReadSource, SnapshotReaderPool, TruthBranchHeadSource,
};
pub use truth_writeback::{
    TruthWritebackAuthority, TruthWritebackAuthorityError, TruthWritebackReceipt,
    TruthWritebackRequest,
};
