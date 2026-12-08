//! Readmission uses the actual World branch source for cache misses.
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::{home_opening, world_home};

#[derive(Clone, Copy)]
enum PageMismatch {
    Branch,
    Commit,
    Schema,
    Scope,
    Checksum,
}

#[test]
fn cold_overlay_pages_require_the_exact_branch_head_schema_scope_and_checksum() {
    let mut states = vec![serde_json::json!({})];
    for mismatch in [
        PageMismatch::Branch,
        PageMismatch::Commit,
        PageMismatch::Schema,
        PageMismatch::Scope,
        PageMismatch::Checksum,
    ] {
        let (exact_hit, mismatched_hit) = check_readmission(mismatch);
        if states.len() == 1 {
            states.push(page_admission_state(None, exact_hit));
        }
        states.push(page_admission_state(Some(mismatch), mismatched_hit));
    }
    if let Some(path) = std::env::var_os("WORTH_SIGNAL_OVERLAY_ITF") {
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({ "states": states })).unwrap(),
        )
        .unwrap();
    }
}

fn page_admission_state(mismatch: Option<PageMismatch>, hit: bool) -> serde_json::Value {
    serde_json::json!({
        "branch": u8::from(matches!(mismatch, Some(PageMismatch::Branch))),
        "commit": u8::from(matches!(mismatch, Some(PageMismatch::Commit))),
        "schema": u8::from(matches!(mismatch, Some(PageMismatch::Schema))),
        "scope": u8::from(matches!(mismatch, Some(PageMismatch::Scope))),
        "checksum": u8::from(matches!(mismatch, Some(PageMismatch::Checksum))),
        "hit": hit,
    })
}

impl PageMismatch {
    fn damage(self, bytes: &mut [u8]) {
        const HEADER: usize = worth_execution::FRAMED_ENVELOPE_HEADER_BYTES;
        // These are the wire offsets of the four independently matched coordinates.
        let field = match self {
            Self::Branch => 24,
            Self::Commit => 32,
            Self::Schema => 40,
            Self::Scope => 72,
            Self::Checksum => {
                *bytes.last_mut().unwrap() ^= 1;
                return;
            }
        };
        bytes[HEADER + field] ^= 1;
        let mut checksum = worth_foundational::Sha256Digest::default();
        checksum.update(&bytes[HEADER..]);
        bytes[20..HEADER].copy_from_slice(&checksum.finish());
    }
}

fn check_readmission(mismatch: PageMismatch) -> (bool, bool) {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let expected = world_home::reference_signal_value(&execution);

    let open = || {
        world_home::open_with_derived_signal(
            home_opening::request(
                directory.path(),
                crate::workload::runtime_builder(crate::schema_transition::SOURCE),
            ),
            &execution,
        )
        .unwrap()
    };

    let calls = AtomicUsize::new(0);
    let fixture = open();
    drop(fixture.bootstrap_root(&execution));
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let (reference, key) = fixture.persist_derived_signal_overlay(&execution, expected);
    close(fixture, &execution);

    let fixture = open();
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    let exact_hit = calls.load(Ordering::SeqCst) == 1;
    assert!(exact_hit, "reopened page was used");
    close(fixture, &execution);

    let incarnation = reference.incarnation();
    let path = directory.path().join(format!(
        "families/signal-overlays/{:016x}-{:016x}/{:016x}-{}/{}-00000000.page",
        incarnation.owner().slot().get(),
        incarnation.ordinal(),
        reference.selected_commit().ordinal(),
        key.schema_version_digest.0.render_hex(),
        key.disclosure_scope_key.0.render_hex(),
    ));
    let mut bytes = std::fs::read(&path).unwrap();
    mismatch.damage(&mut bytes);
    std::fs::write(path, bytes).unwrap();

    let fixture = open();
    fixture
        .home
        .storage()
        .reclaim_within_budget(
            &execution,
            worth_store_application::facade::PhysicalReclaimBudget::new(64, 16 << 20),
        )
        .unwrap();
    let recomputed = fixture.read_derived_signal_overlay(&execution, &calls);
    assert_eq!(recomputed, expected);
    let mismatched_hit = calls.load(Ordering::SeqCst) == 1;
    assert!(!mismatched_hit, "cache refusal forced the evaluator");
    fixture.persist_derived_signal_overlay(&execution, recomputed);
    close(fixture, &execution);

    let fixture = open();
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2, "replacement page was used");
    close(fixture, &execution);
    (exact_hit, mismatched_hit)
}

fn close(fixture: world_home::WorldHomeFixture, request: &ExecutionRequest<'_, '_>) {
    let outcome = fixture
        .home
        .close(request)
        .unwrap_or_else(|cause| panic!("actual Home close: {:?}", cause.reason()));
    assert!(matches!(
        outcome,
        worth_store_application::ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_),
            ..
        }
    ));
}
