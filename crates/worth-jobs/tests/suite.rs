#![forbid(unsafe_code)]

mod suite {
    mod admission_trace;
    mod answers;
    mod attempt_custody;
    mod authority;
    mod corrupt_intakes;
    mod corrupt_records;
    mod deadlines;
    mod effect_ledger_integration;
    mod epochs;
    mod feature_jobs;
    mod forged_webhook_delivery;
    mod formal_vectors;
    mod http;
    mod input_blobs;
    mod lifecycle;
    mod outbound_webhook;
    mod output_families;
    mod plugin_features;
    mod plugin_fences;
    mod plugin_lifecycle;
    mod plugin_mart;
    mod plugin_recovery;
    mod plugin_versions;
    mod plugin_world;
    mod purposed_agents;
    mod retired_questions;
    mod sealed_surface;
    mod staging_jobs;
    mod staging_races;
    mod staging_recovery;
    mod staging_webhooks;
    mod staging_world;
    mod webhook_admission;
    mod webhook_http;
    mod webhook_ingress;
    mod webhook_races;
    mod webhook_verifiers;
    mod webhook_world;
    mod worker_control;
    mod world;
}
