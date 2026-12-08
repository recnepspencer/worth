use std::{env, process::Command};

const ISOLATED_TEST: &str = "WORTH_STORE_RECOVERY_ISOLATED_TEST";
const COMPLETED: &str = "recovery lifecycle assertions completed";

pub(super) fn run(test_path: &str, assert_lifecycle: impl FnOnce()) {
    let (_, test) = test_path.split_once("::").expect("qualified test name");
    if env::var(ISOLATED_TEST).as_deref() == Ok(test) {
        assert_lifecycle();
        println!("{COMPLETED}");
        return;
    }

    // Allocation and lifecycle counters are process-wide.
    let output = Command::new(env::current_exe().expect("current recovery court"))
        .args(["--exact", test, "--nocapture"])
        .env(ISOLATED_TEST, test)
        .output()
        .expect("isolated lifecycle test process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == COMPLETED),
        "isolated lifecycle test {test} failed\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}
