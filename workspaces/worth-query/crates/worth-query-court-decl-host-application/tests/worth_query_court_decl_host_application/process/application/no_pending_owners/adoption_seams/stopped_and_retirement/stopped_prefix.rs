use super::*;

pub(super) fn two_branches(home: &Home) -> (WorthQueryProductBranch, WorthQueryProductBranch) {
    let host = home.runtime();
    let root = host.current_world();
    let inventory = host
        .with_host_advancement(|phase| host.runtime().branches().inventory(&phase).unwrap())
        .unwrap();
    assert_eq!(
        inventory.iter().len(),
        2,
        "predecessor created two branches"
    );
    let child = inventory.iter().find(|b| *b != root).unwrap();
    (root, child)
}

pub(in super::super) fn child_stopped_prefix(
    location: &Path,
    markers: &Path,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    advance_first_branch: bool,
) -> ! {
    let home = open_home(location, false, execution, None);
    let (a, b) = two_branches(&home);
    let host = home.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(host.runtime().installed_schema(), &scope);
    let target = *host
        .supported_program::<RetentionProgramP1>()
        .unwrap()
        .owned_revision();
    let coverage = host
        .runtime()
        .branches()
        .program_adoption_coverage(&[a, b], NonZeroUsize::new(2).unwrap())
        .unwrap();
    let mut set = host
        .runtime()
        .request(&principal, &scope)
        .on_branches(coverage, &[a, b])
        .unwrap()
        .programs()
        .adopt(&target)
        .unwrap()
        .prepare(64)
        .unwrap();
    let stale_branch = if advance_first_branch { b } else { a };
    assert_eq!(
        settle(set_retention(host, stale_branch, 8, 0xB501)),
        RetentionVerdict::Performed(8)
    );
    if advance_first_branch {
        let Some(Progress::Performed { branch, .. }) =
            set.advance(host.runtime(), &principal, &scope).unwrap()
        else {
            panic!("first branch must publish before stopping on branch 1");
        };
        assert_eq!(*branch, a);
    }
    let Some(Progress::ProductUnpublished { branch, adoption }) =
        set.advance(host.runtime(), &principal, &scope).unwrap()
    else {
        panic!("moved branch must stop the set");
    };
    assert_eq!(*branch, stale_branch);
    assert_eq!(
        adoption.before_effect_refusal(),
        Some(worth_query_host::facade::runtime::NoEffectCause::StaleExpectedProductHead)
    );
    let _stopped = set
        .begin_resume(host.runtime(), &scope)
        .unwrap_or_else(|(cause, _)| panic!("RetainStopped must publish: {cause:?}"));
    crate::killed_child::announce(&markers.join("ready"), b"stopped prefix durable");
    crate::killed_child::park();
}

pub(super) fn kill_child_after_stopped_prefix(location: &Path, mode: &str) {
    predecessor(location, true);
    assert_eq!(
        run_child(location, mode).0,
        crate::killed_child::ChildEnd::KilledAtPark,
        "{mode}"
    );
}
