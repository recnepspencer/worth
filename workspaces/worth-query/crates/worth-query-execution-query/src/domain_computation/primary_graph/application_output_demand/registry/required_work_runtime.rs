//! Runtime test doors over `WorthQueryOutputDemandRegistry` retained on
//! `WorthQueryPrimaryGraphApplicationRuntime`.

use worth_query_execution_lineage::facade::primary_graph::application_output_demand::registry::join_observation;
use worth_query_execution_lineage::facade::primary_graph::application_output_demand::registry::join_observation::StableJoinPauseForTest;
use worth_query_execution_lineage::facade::primary_graph::application_output_demand::registry::WorthQueryAcceptedOutputAuthority;

use worth_runtime_world::facade::CompositeCommitIdentity as Commit;

mod coordination;
