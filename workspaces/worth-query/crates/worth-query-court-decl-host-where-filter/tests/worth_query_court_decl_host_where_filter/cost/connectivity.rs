//! Allocation scaling of a fixed walk through a growing scope.
use crate::live_whole_result::inspection_courts::connectivity::rooted_connectivity_allocations;

#[test]
fn rooted_connectivity_allocations_stay_bounded_as_its_scope_grows() {
    // Nextest already isolates the process-wide allocator from other courts.
    if std::env::var_os("NEXTEST").is_none()
        && std::env::var_os("WORTH_CONNECTIVITY_COST_CHILD").is_none()
    {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cost::rooted_connectivity_allocations_stay_bounded_as_its_scope_grows",
                "--test-threads=1",
            ])
            .env("WORTH_CONNECTIVITY_COST_CHILD", "1")
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && output.contains("1 passed"),
            "{output}"
        );
        return;
    }
    let small = rooted_connectivity_allocations(100);
    let large = rooted_connectivity_allocations(2_000);
    println!("allocations for walk, closure and reaches at 100 and 2,000 unrelated rows: {small:?} and {large:?}");
    for (small, large) in small.into_iter().zip(large) {
        assert!(small > 0);
        assert!(
            large * 100 <= small * 115,
            "rooted allocations grew from {small} to {large}"
        );
    }
}
