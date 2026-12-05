use super::*;
use crate::causal_merge_dx::program::{seed, MeasureConfig, PartHome};
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity, WorthQueryHomeConfig,
};

fn refused(freshness: u8, subject: &str) {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    let config = WorthQueryHomeConfig::new(build, (MeasureConfig::default(),))
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    let opened = GAUGE_FRESHNESS.with(|choice| {
        let before = choice.replace(freshness);
        let opened = PartHome::open_memory(config);
        choice.set(before);
        opened
    });
    let Err(denial) = opened else {
        panic!("the producer graph installed");
    };
    let detail = format!("{denial:?}");
    assert!(
        detail.contains("ProducerBindingMeaningMismatch") && detail.contains(subject),
        "{detail}"
    );
}

#[test]
fn a_settled_upstream_family_without_a_fresh_case_refuses_installation() {
    refused(UNCERTIFIED, "causal-merge.dx.fresh-remeasure.v1");
}

#[test]
fn a_cross_family_settlement_cycle_refuses_installation() {
    refused(CYCLIC, "causal-merge.dx.gauge");
}
