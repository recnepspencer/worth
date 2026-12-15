use std::time::Duration;
use worth_query_host::PurposeId;
use worth_sso::{WorkloadCredential, WorkloadKind, WorkloadSpec};

fn shared_secret() -> WorkloadSpec {
    let ttl = Duration::from_secs(60);
    WorkloadSpec::new("indexer", WorkloadKind::Worker, "s3cr3t", PurposeId::new(7), "app", ttl)
        .unwrap()
}

fn secret_bytes() -> WorkloadCredential {
    WorkloadCredential::from(*b"0123456789abcdef0123456789abcdef")
}

fn secret_variant() -> WorkloadCredential {
    WorkloadCredential::ClientSecret(String::from("s3cr3t"))
}

fn main() {
    let _ = (shared_secret, secret_bytes, secret_variant);
}
