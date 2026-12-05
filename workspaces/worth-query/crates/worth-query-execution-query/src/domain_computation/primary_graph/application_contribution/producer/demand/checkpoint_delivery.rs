use super::own_effect_observation::{self, Stage};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::progression::denial;
use super::{
    WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};

use crate::domain_computation::primary_graph::application_output_demand::{
    WorthQueryAcceptedOutputAuthority, WorthQueryCompletedOutputDemand,
    WorthQueryOutputCheckpoint as Checkpoint, WorthQueryOutputClaimIdentity,
    WorthQueryOutputDemandInterest, WorthQueryPendingOutputDelivery as Delivery,
};

mod publication;
mod recovered;
mod selected;
mod selected_binding;
use selected_binding::SelectedDeliveryBinding;
mod unpublished;

pub struct PreparedSelectedDelivery<'a> {
    lowering: SelectedDeliveryBinding<'a>,
    ordinal: usize,
    preserved: bool,
}

mod court_doors_for_test;

mod coordination;
