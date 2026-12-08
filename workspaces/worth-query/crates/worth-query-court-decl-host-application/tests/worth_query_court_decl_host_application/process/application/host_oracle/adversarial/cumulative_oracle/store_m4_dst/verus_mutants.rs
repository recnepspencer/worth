//! Verus production-body mutant kills on ALL 3 Verus kernels (`pin_table_kernel`,
//! `allocation_generation_guard`, `reclamation_plan_validator`) parsing explicit
//! `verification results:: <V> verified, <E> errors` counts and asserting zero
//! Rust compiler errors (`error[E`) and explicit Verus postcondition failure!
use std::path::Path;
use std::process::Command;

fn verus_is_required() -> bool {
    std::env::var("WORTH_REQUIRE_VERUS_MUTANT_KILL")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn find_python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

fn verus_available() -> bool {
    let root = super::repo_root();
    let runner = root.join("tools/verus/run_verus.py");
    if !runner.is_file() {
        return false;
    }
    Command::new(find_python())
        .current_dir(&root)
        .arg(&runner)
        .arg("version")
        .output()
        .is_ok_and(|out| out.status.success())
}

fn copy_dir_rs(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            std::fs::copy(&path, dst.join(entry.file_name())).unwrap();
        }
    }
}

fn parse_verus_results(output: &str) -> Option<(u64, u64)> {
    for line in output.lines() {
        if let Some(rest) = line.split("verification results::").nth(1) {
            let parts: Vec<&str> = rest.split(',').collect();
            if parts.len() >= 2 {
                let verified = parts[0].split_whitespace().next()?.parse::<u64>().ok()?;
                let errors = parts[1].split_whitespace().next()?.parse::<u64>().ok()?;
                return Some((verified, errors));
            }
        }
    }
    None
}

fn verify_one_verus_kernel_mutant_kill(
    kernel_rel_dir: &str,
    target_file: &str,
    from: &str,
    to: &str,
    expected_diag: &str,
    label: &str,
) {
    let root = super::repo_root();
    let runner = root.join("tools/verus/run_verus.py");
    let kernel_dir = root.join(kernel_rel_dir);

    let pass_out = Command::new(find_python())
        .current_dir(&root)
        .arg(&runner)
        .arg("check")
        .arg(kernel_dir.join("mod.rs"))
        .args(["--crate-type", "lib"])
        .output()
        .unwrap_or_else(|e| panic!("{label}: invoke run_verus.py: {e}"));
    let pass_combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&pass_out.stdout),
        String::from_utf8_lossy(&pass_out.stderr)
    );
    assert!(
        pass_out.status.success(),
        "{label}: unmodified kernel failed Verus:\n{pass_combined}"
    );
    let (v_ok, e_ok) = parse_verus_results(&pass_combined)
        .unwrap_or_else(|| panic!("{label}: missing `verification results::`:\n{pass_combined}"));
    assert!(
        v_ok > 0 && e_ok == 0,
        "{label}: unmodified kernel expected (>0 verified, 0 errors), got ({v_ok}, {e_ok})"
    );

    let tmp = tempfile::tempdir().unwrap();
    copy_dir_rs(&kernel_dir, tmp.path());
    let mutated_file = tmp.path().join(target_file);
    let src = std::fs::read_to_string(&mutated_file).unwrap();
    assert!(
        src.contains(from),
        "{label}: snippet not found in {target_file}"
    );
    std::fs::write(&mutated_file, src.replacen(from, to, 1)).unwrap();

    let fail_out = Command::new(find_python())
        .current_dir(&root)
        .arg(&runner)
        .arg("check")
        .arg(tmp.path().join("mod.rs"))
        .args(["--crate-type", "lib"])
        .output()
        .unwrap_or_else(|e| panic!("{label}: invoke run_verus.py on mutant: {e}"));
    let fail_combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&fail_out.stdout),
        String::from_utf8_lossy(&fail_out.stderr)
    );
    assert!(
        !fail_out.status.success(),
        "{label}: Verus unexpectedly verified mutated production kernel!"
    );
    assert!(
        !fail_combined.contains("error[E"),
        "{label}: mutant failed with Rust compile error instead of Verus verification error:\n{fail_combined}"
    );
    let (_, e_mut) = parse_verus_results(&fail_combined).unwrap_or_else(|| {
        panic!("{label}: mutant output missing `verification results::`:\n{fail_combined}")
    });
    assert!(
        e_mut >= 1,
        "{label}: expected Verus errors >= 1, got {e_mut}:\n{fail_combined}"
    );
    assert!(
        fail_combined.contains(expected_diag),
        "{label}: expected Verus diagnostic `{expected_diag}`, got:\n{fail_combined}"
    );
}

pub(super) fn verify_all_three_verus_kernel_mutant_kills() {
    if !verus_available() {
        assert!(
            !verus_is_required(),
            "WORTH_REQUIRE_VERUS_MUTANT_KILL=1 is set but Verus executable is unavailable"
        );
        return;
    }
    verify_one_verus_kernel_mutant_kill(
        "workspaces/worth-store/crates/worth-store/src/pin_table_kernel",
        "transitions.rs",
        "if entry.active_reader_loans == 0 && entry.live_child_pins == 0 {",
        "if entry.live_child_pins == 0 {",
        "postcondition not satisfied",
        "verus-kernel-1-pin-table",
    );
    verify_one_verus_kernel_mutant_kill(
        "workspaces/worth-store/crates/worth-store-buffer-pool/src/allocation_generation_guard",
        "mod.rs",
        "admits && writebacks_drained(range, writes) && exceeds_seen_generations(range, seen, next)",
        "admits && exceeds_seen_generations(range, seen, next)",
        "postcondition not satisfied",
        "verus-kernel-2-allocation-generation-guard",
    );
    verify_one_verus_kernel_mutant_kill(
        "workspaces/worth-store/crates/worth-store/src/reclamation_plan_validator",
        "mod.rs",
        "if !candidate_disjoint(candidate, reach) {",
        "if false {",
        "postcondition not satisfied",
        "verus-kernel-3-reclamation-plan-validator",
    );
}
