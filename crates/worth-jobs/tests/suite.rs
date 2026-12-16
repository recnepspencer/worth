#![forbid(unsafe_code)]

mod suite {
    mod admission_trace;
    mod authority;
    mod epochs;
    mod http;
    mod lifecycle;
    mod outbound_webhook;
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
    mod world;
}
