use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::facade::{
    BridgeDiagnosticsTier, BridgeMappingContext, BridgeRouteRequest, BridgeRuntimePolicy,
    FineGrainedMatchStatus, SubscriptionSliceKind,
};

use super::support::{
    build_runtime, committed_patch, committed_patch_items, registration,
    surface_widening_registration,
};
use crate::harness::fixtures::RecordingSignalBridgeSink;

mod route_identity;
