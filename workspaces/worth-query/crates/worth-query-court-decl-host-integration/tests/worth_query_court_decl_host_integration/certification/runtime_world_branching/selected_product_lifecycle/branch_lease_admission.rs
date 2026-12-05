//! A lease-only branch admission carries exactly the coordinates a full
//! selection would, refuses exactly as a full selection does, and does no
//! Query basis work.
use super::*;
use worth_query_host::facade::product::WorthQueryProductBranchAdmissionRefusalKind as Refusal;

type Coordinates = (String, u64, u64, u64);

macro_rules! coordinates {
    ($lease:expr) => {{
        let lease = $lease;
        let coordinates: Coordinates = (
            lease.branch_identity().name().as_str().to_owned(),
            lease.lifecycle_incarnation().ordinal(),
            lease.reference_generation().get(),
            lease.selected_commit().ordinal(),
        );
        coordinates
    }};
}

fn admitted_and_selected(
    world: &CourtroomWorld,
    branch: worth_query_host::facade::product::WorthQueryProductBranch,
) -> (Coordinates, Coordinates) {
    world
        .application
        .with_host_advancement(|phase| {
            let admitted = world
                .application
                .on_branch(branch)
                .admit_lease(&phase)
                .expect("an owned live branch admits its lease");
            let selected = world
                .application
                .on_branch(branch)
                .select(&phase)
                .expect("an owned live branch selects");
            (coordinates!(&admitted), coordinates!(selected.product()))
        })
        .expect("installed host call opens")
}

#[test]
fn admitted_lease_carries_the_selected_head_coordinates() {
    let world = CourtroomWorld::publish("ready");
    let branch = world.application.current_world();
    let (admitted, selected) = admitted_and_selected(&world, branch);
    assert_eq!(admitted, selected);

    world
        .change_input_on_branch(branch, "lease-admission-head-move")
        .require_committed()
        .expect("the branch commits once");
    let (moved, moved_selected) = admitted_and_selected(&world, branch);
    assert_eq!(moved, moved_selected);
    assert_ne!(
        moved.3, admitted.3,
        "a lease admitted after a commit names the new head, never the earlier one"
    );
}

#[test]
fn admitted_lease_does_no_query_basis_work() {
    let world = CourtroomWorld::publish("ready");
    let branch = world.application.current_world();
    let observer = world.application.application_query_basis_observer();
    let before = observer.observe();
    world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .on_branch(branch)
                .admit_lease(&phase)
                .expect("an owned live branch admits its lease")
        })
        .expect("installed host call opens");
    assert_eq!(observer.observe().acquisitions(), before.acquisitions());
}

#[test]
fn admitted_lease_refuses_foreign_and_retired_tokens_as_selection_does() {
    let world = CourtroomWorld::publish("ready");
    let foreign = CourtroomWorld::publish("ready");
    let refusals = |branch| {
        world
            .application
            .with_host_advancement(|phase| {
                let admitted = world
                    .application
                    .on_branch(branch)
                    .admit_lease(&phase)
                    .err();
                let selected = world.application.on_branch(branch).select(&phase).err();
                (admitted, selected)
            })
            .expect("installed host call opens")
    };
    let (admitted, selected) = refusals(foreign.application.current_world());
    assert_eq!(
        admitted,
        Some(WorthQueryProductBranchAdmissionDenial::Refused(
            Refusal::ForeignOwner
        ))
    );
    assert_eq!(admitted, selected);

    let retired = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .branches()
                .fork(world.application.current_world())
                .components(|components| {
                    components
                        .reuse_exact_relational_basis()
                        .reuse_exact_signal_basis()
                })
                .create(&phase)
                .expect("the owned reuse branch must publish")
        })
        .expect("installed host call opens");
    world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .on_branch(retired)
                .close(&phase)
                .expect("an unretained public product can close")
        })
        .expect("installed host call opens");
    let (admitted, selected) = refusals(retired);
    assert_eq!(
        admitted,
        Some(WorthQueryProductBranchAdmissionDenial::Refused(
            Refusal::RetiredBranch
        ))
    );
    assert_eq!(admitted, selected);
}

#[test]
fn admitted_lease_refuses_foreign_phase_as_selection_does() {
    let world = CourtroomWorld::publish("ready");
    let foreign = CourtroomWorld::publish("ready");
    let branch = world.application.current_world();
    let (admitted, selected) = foreign
        .application
        .with_host_advancement(|foreign_phase| {
            let admitted = world
                .application
                .on_branch(branch)
                .admit_lease(&foreign_phase)
                .err();
            let selected = world
                .application
                .on_branch(branch)
                .select(&foreign_phase)
                .err();
            (admitted, selected)
        })
        .expect("foreign installed host call opens");
    assert_eq!(
        admitted,
        Some(WorthQueryProductBranchAdmissionDenial::Refused(
            Refusal::ForeignPhase
        ))
    );
    assert_eq!(admitted, selected);
}
