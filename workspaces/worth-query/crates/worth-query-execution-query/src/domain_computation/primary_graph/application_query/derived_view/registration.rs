use std::sync::Arc;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;

use worth_query_declaration::facade::application_query::ApplicationDerivedViewDefinition;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQuery, WorthQueryInstalledApplicationQueryAuthorization,
};

pub use super::retention::{ManagedDerivedViewState, WorthQueryManagedDerivedViewDenial as Denial};
pub use super::{
    WorthQueryManagedDerivedValue, WorthQueryManagedDerivedView,
    WorthQueryManagedDerivedViewSnapshot,
};
use crate::basis::WorthQueryProductBranchLease;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationOneShotResult;

pub mod collection;

mod coordination;
