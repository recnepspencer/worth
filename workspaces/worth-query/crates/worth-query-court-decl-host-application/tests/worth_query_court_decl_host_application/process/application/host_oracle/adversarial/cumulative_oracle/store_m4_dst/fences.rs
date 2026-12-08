//! External-crate stable-`rustc` `trybuild` compile-fail & compile-pass fences
//! against the REAL public release crate graph + real `boundary-check` execution
//! covering ALL 4 fence families of `plans/database-foundation/milestone-4.md` §11:
//! 1. Head/History type fence
//! 2. `ReaderLoan` lifetime & opaque token/`PinId`/`HomeRootManifest`/`ExtentAllocationGeneration` fence
//! 3. Physical boundary & MVCC-vocabulary fence (external `trybuild` + real `boundary-check` run)
//! 4. Bounded streaming (`ValueReader` + `HistoricalCursor`) & summary authority fence
use std::process::Command;

pub(super) fn verify_all_four_external_crate_fence_families() {
    let root = super::repo_root();

    // 1. Run the standalone release-graph external-crate `trybuild` test suite
    // (`docs/dx-reference/store_m4_spike`) against the REAL public crates with
    // checked `.stderr` snapshots (one prohibited operation per fixture) and
    // compiling positive controls (`pass_f1..pass_f4`).
    let spike_manifest = root.join("docs/dx-reference/store_m4_spike/Cargo.toml");
    let trybuild_out = Command::new("cargo")
        .current_dir(&root)
        .env_remove("TRYBUILD")
        .args([
            "test",
            "--manifest-path",
            spike_manifest
                .to_str()
                .expect("spike Cargo.toml utf-8 path"),
            "--test",
            "real_crate_compile_fail_fences",
        ])
        .output()
        .expect("invoke cargo test for real-crate trybuild fences");
    assert!(
        trybuild_out.status.success(),
        "real-crate trybuild fences failed!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&trybuild_out.stdout),
        String::from_utf8_lossy(&trybuild_out.stderr),
    );

    // 2. Run the REAL `boundary-check` tool against `tools/boundary-check/config/road1.toml`
    // to prove Family 3's physical MVCC/branch-vocabulary & crate-boundary rules pass live.
    let bc_manifest = root.join("tools/boundary-check/Cargo.toml");
    let bc_out = Command::new("cargo")
        .current_dir(&root)
        .args([
            "run",
            "--release",
            "--quiet",
            "--manifest-path",
            bc_manifest
                .to_str()
                .expect("boundary-check Cargo.toml utf-8 path"),
            "--",
            "--root",
            ".",
            "--config",
            "tools/boundary-check/config/road1.toml",
        ])
        .output()
        .expect("invoke real boundary-check tool");
    assert!(
        bc_out.status.success(),
        "real boundary-check failed for road1.toml!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&bc_out.stdout),
        String::from_utf8_lossy(&bc_out.stderr),
    );
}
