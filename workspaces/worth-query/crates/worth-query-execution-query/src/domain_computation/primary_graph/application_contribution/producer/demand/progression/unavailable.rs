//! Finish a failed original demand without scheduling or invoking its producer.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

mod coordination;
