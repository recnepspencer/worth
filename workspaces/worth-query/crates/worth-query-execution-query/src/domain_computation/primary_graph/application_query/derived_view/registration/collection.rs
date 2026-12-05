//! One retained collection with an independently admitted public entry query.

use worth_query_declaration::facade::{
    application_query::ApplicationDerivedViewDefinition, application_schema::ApplicationSchema,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

pub use super::{Denial, WorthQueryManagedDerivedValue, WorthQueryManagedDerivedView};
use crate::basis::WorthQueryProductBranchLease;
pub use crate::domain_computation::primary_graph::application_query::{
    WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationProjection,
};

pub mod pair;

mod coordination;
