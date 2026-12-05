//! Whether one committed effect may leave the environment that committed it.
//!
//! Every physical contact passes here, so no handle, worker or recovery can
//! send what a fork holds. The decision reads the branch that committed the
//! effect, never the caller's claim about where it runs.
use super::*;

use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

mod coordination;
