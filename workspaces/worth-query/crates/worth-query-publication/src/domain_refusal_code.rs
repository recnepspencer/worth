//! The structural code of a handler denial, never its message.

use std::any::Any;

use worth_query_execution::facade::domain_refusal::{
    WorthQueryDomainRefusal, WorthQueryDomainRefusalCarrier,
};
use worth_query_execution::facade::primary_graph::WorthQueryOperationBodyDenial;

/// The refusal code a stock handler denial carries. A binding whose `Denial`
/// is its own type reports `None`: nothing here can name its fields.
pub fn stock_domain_refusal_code<D: 'static>(denial: &D) -> Option<String> {
    let denial: &dyn Any = denial;
    let refusal = match denial.downcast_ref::<WorthQueryOperationBodyDenial>() {
        Some(body) => body.domain_refusal(),
        None => denial.downcast_ref::<WorthQueryDomainRefusal>(),
    };
    refusal.map(|refusal| refusal.code().to_owned())
}
