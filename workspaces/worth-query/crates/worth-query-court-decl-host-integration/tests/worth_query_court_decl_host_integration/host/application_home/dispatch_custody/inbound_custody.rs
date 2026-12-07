//! Genuine Directory callback, pending, transport and terminal-ACK journeys.
use super::*;
use std::num::NonZeroUsize;
use worth_query_host::facade::primary_graph::{
    WorthQueryInboundAdmissionDenial as Denial, WorthQueryInboundPermanentDenialKind as Conflict,
    WorthQueryInboundReceiptPosture as Posture,
};
mod fixture;
use fixture::*;
mod acknowledgement;
mod atomic;
mod branch_custody;
mod fork_quarantine;
mod index_repair;
mod reopening;
mod scoped_fork_custody;
mod transport;
mod unpublished;

mod empty_original;

mod workspace_navigation_court;
