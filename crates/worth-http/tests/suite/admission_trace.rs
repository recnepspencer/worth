//! Conformance with the Quint model `proofs/quint/HttpAdmissionShutdown.qnt`:
//! a live server driven through uploads, a stream, a drain, a refused
//! request and a shutdown, observed after each event through the gate
//! snapshot and the home's staging-lease census, must write the ITF trace
//! committed as `proofs/quint/conformance/http_admission.itf.json`, which
//! `tools/quint/run_quint.py trace` replays through `HttpAdmissionTrace`.
//! Set `WORTH_BLESS_TRACES=1` to rewrite it after an intended change.

use http::{Method, StatusCode};
use worth_http::{AdmissionPhase, PqTlsPolicy};

use super::fixture::{ledger_hook, router, world, World};
use super::wire::{serve, shut_down, Served};

const TRACE: &str = include_str!("../../../../proofs/quint/conformance/http_admission.itf.json");
const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");

fn int(value: u64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

/// The model's observation after `event`.
fn observe(event: &str, served: &Served, world: &World) -> String {
    let gate = served.handle.gate().snapshot();
    let phase = match gate.phase {
        AdmissionPhase::Open => "Open",
        AdmissionPhase::Draining => "Draining",
        AdmissionPhase::Closed => "Closed",
    };
    let staged = world.home.census().unwrap().blob_staging_leases;
    format!(
        "\"event\": \"{event}\", \"phase\": \"{phase}\", \"requests\": {}, \"streams\": {}, \"leases\": {}, \"staged\": {}",
        int(gate.requests),
        int(gate.streams),
        int(gate.leases),
        int(staged)
    )
}

fn itf(states: &[String]) -> String {
    let lines: Vec<String> = states
        .iter()
        .enumerate()
        .map(|(index, fields)| format!("    {{ \"#meta\": {{ \"index\": {index} }}, {fields} }}"))
        .collect();
    format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

#[tokio::test]
async fn admission_and_shutdown_follow_the_quint_model() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let mut states = vec![observe("start", &served, &world)];

    let first = client.send(Method::POST, "/scans", &[ALICE], b"ab").await;
    let first = first.header("location").unwrap().to_owned();
    states.push(observe("begin", &served, &world));
    let _live = client.open(Method::GET, "/live", &[ALICE], b"").await;
    states.push(observe("stream", &served, &world));
    let appended = client
        .send(
            Method::PATCH,
            &first,
            &[ALICE, ("upload-offset", "2")],
            b"cd",
        )
        .await;
    assert_eq!(appended.status, StatusCode::NO_CONTENT);
    states.push(observe("append", &served, &world));
    client.send(Method::POST, "/scans", &[ALICE], b"ef").await;
    states.push(observe("begin", &served, &world));
    let committed = client
        .send(Method::POST, &format!("{first}/commit"), &[ALICE], b"")
        .await;
    assert_eq!(committed.status, StatusCode::OK);
    states.push(observe("commit", &served, &world));

    served.handle.drain().await;
    states.push(observe("drain", &served, &world));
    let refused = client
        .send(Method::POST, "/tickets", &[ALICE], b"rent 1")
        .await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    states.push(observe("refused", &served, &world));
    shut_down(&served).await;
    states.push(observe("close", &served, &world));

    let produced = itf(&states);
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!(
            "{}/../../proofs/quint/conformance/http_admission.itf.json",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, &produced).unwrap();
        return;
    }
    assert_eq!(
        produced, TRACE,
        "http_admission.itf.json no longer matches production; replay it and bless"
    );
}
