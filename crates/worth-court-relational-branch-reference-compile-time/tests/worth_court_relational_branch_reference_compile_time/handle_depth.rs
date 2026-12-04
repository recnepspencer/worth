//! Compile the public handle families as external crates with 32 levels each.
use std::path::Path;

#[test]
fn public_handles_fit_the_external_send_sync_budget() {
    let sources = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/worth_court_relational_branch_reference_compile_time",
        "/sources/worth_relational/ui/handle_depth"
    ));
    for name in [
        "runtime_handles.rs",
        "read_handles.rs",
        "transaction_handles.rs",
    ] {
        worth_testkit_compiler::compiled(sources.join(name))
            .unwrap_or_else(|denial| panic!("{name}: {denial}"));
    }
}
