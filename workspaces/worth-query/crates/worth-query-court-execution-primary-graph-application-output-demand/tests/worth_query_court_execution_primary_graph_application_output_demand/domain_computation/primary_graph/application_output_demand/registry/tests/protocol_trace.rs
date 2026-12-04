//! ITF projection of the existing registry scenarios. These are court-side
//! observations of actual states and responses, with trace-local caller names.

use super::{
    DemandState, WorthQueryOutputDemandInterest, WorthQueryOutputDemandKey,
    WorthQueryOutputDemandRegistry,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::row_stage::OutputRowStage;

pub(super) struct ProtocolTrace {
    directory: Option<PathBuf>,
    states: Vec<Value>,
}

impl ProtocolTrace {
    pub(super) fn new(
        registry: &WorthQueryOutputDemandRegistry,
        key: &WorthQueryOutputDemandKey,
    ) -> Self {
        let mut trace = Self {
            directory: std::env::var_os("WORTH_OUTPUT_DEMAND_ITF_DIR").map(PathBuf::from),
            states: Vec::new(),
        };
        trace.observe(registry, key, None, "Init", 0);
        trace
    }

    pub(super) fn observe(
        &mut self,
        registry: &WorthQueryOutputDemandRegistry,
        key: &WorthQueryOutputDemandKey,
        observer: Option<&WorthQueryOutputDemandInterest>,
        took: &str,
        caller: u8,
    ) {
        if self.directory.is_none() {
            return;
        }
        let (phase, interests, prerequisites, committed) = {
            let state = registry.state_for_test().lock().unwrap();
            let records = state.records_for_test();
            if records.contains_key_for_test(key) {
                let row = &records[key];
                let (phase, committed) = match row.state_for_test() {
                    DemandState::Admitted => ("Admitted", false),
                    DemandState::Scheduling => ("Scheduling", false),
                    DemandState::Scheduled => ("Scheduled", false),
                    DemandState::Running => ("Running", false),
                    DemandState::Output(output) => {
                        ("Output", output.published_commit_for_test().is_some())
                    }
                    DemandState::Failed(_) => ("Failed", false),
                };
                (
                    phase,
                    *row.interests_for_test(),
                    row.prerequisites_for_test().len(),
                    committed,
                )
            } else {
                ("Absent", 0, 0, false)
            }
        };
        let stage = observer.map_or("Absent", |interest| match registry.row_stage(interest) {
            OutputRowStage::BeforeReady => "BeforeReady",
            OutputRowStage::Driven => "Driven",
            OutputRowStage::Stopped(_) => "Stopped",
            OutputRowStage::PublicationPending => "PublicationPending",
            OutputRowStage::Published => "Published",
            OutputRowStage::Ready(_) => "Ready",
        });
        self.states.push(json!({
            "#meta": { "index": self.states.len() },
            "took": took, "caller": caller, "phase": phase, "stage": stage,
            "interests": interests, "prerequisites": prerequisites, "committed": committed,
        }));
    }

    pub(super) fn write(self, name: &str) {
        let Some(directory) = self.directory else {
            return;
        };
        std::fs::create_dir_all(&directory).unwrap();
        let trace = json!({
            "#meta": { "format": "ITF" },
            "vars": ["took", "caller", "phase", "stage", "interests", "prerequisites", "committed"],
            "states": self.states,
        });
        std::fs::write(
            directory.join(format!("{name}.itf.json")),
            serde_json::to_vec_pretty(&trace).unwrap(),
        )
        .unwrap();
    }
}
