#![forbid(unsafe_code)]

mod suite {
    mod bounded_compute_and_reading;
    mod buyer;
    mod certification;
    mod certification_world;
    mod codec_evolution;
    mod desk_world;
    mod forks;
    mod manifests;
    mod memo_writer_and_class_owners;
    mod merge_candidates;
    mod nested_confined_produce;
    use worth::ops::{
        CancellationSource, JobContext, MemoWriter, OpsHome, OpsPreviewExt, ReadHeadOpsExt,
    };
    use worth::platform::host::WorldRead;
    use worth::platform::{Declares, NoRefusal, Producer, ProgramScope, QuestionSpec};
    use worth::prelude::*;
    #[path = "../../../../crates/worth-query-open/tests/suite/question_job.rs"]
    mod one_job;
    mod passkey_device;
    mod price_review;
    mod purchase_flow;
    mod reference_and_keyed_child_seals;
    mod revocation;
    mod scopes_and_gate_subjects;
    mod shipment_webhooks;
    mod sso_messages;
    mod suspension;
    mod wire;
    mod workload_certification;
    mod zombie_leases;
}
