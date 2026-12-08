//! WORTH CAD local edits of one face inside the 768-face placement group,
//! end to end under a 128 KiB head working set: an edit reseals only the head
//! page holding its face (sparse custody, layered publication), a checkpoint
//! writes only the resealed members, a graceful reopen stays bounded, and an
//! edit in another page survives a crash through WAL recovery. Every face
//! then reads back exactly as in a warm reference Home that ran the same
//! commits, and the reference-budget readmission of every resealed region
//! recomputes its content commitment from its rows and matches its leaf.
use super::super::{commit, member_reads, open_profiled, read_entity, WorldHome};
use super::{build_high_degree_vertex, import_budget, kernel_budget};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;

const HEAD_BYTES: u64 = 128 * 1024;
/// Faces in head pages 0 and 21 of the group (32 faces per page).
const FIRST_EDIT: usize = 5;
const SECOND_EDIT: usize = 700;
/// Untouched faces at the start, middle and end of the group.
const UNTOUCHED: [usize; 3] = [0, 383, 767];

fn assert_bounded(home: &WorldHome, step: &str) {
    let pressure = home
        .home
        .relational()
        .runtime()
        .inspect_what_happened()
        .residency_pressure()
        .unwrap();
    eprintln!("CAD local edit {step}: {pressure:?}");
    assert!(
        pressure.head_resident_bytes <= HEAD_BYTES && pressure.head_borrowed_bytes == 0,
        "{step} stays inside the 128 KiB head working set: {pressure:?}"
    );
}

/// Imports the model, then runs the edit lifecycle under `budget`: edit,
/// checkpoint, close, reopen, edit another page and crash. Returns the
/// faces; `tight` asserts the head working set after every step.
fn run(
    location: &std::path::Path,
    budget: ResidencyBudget,
    tight: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> Vec<EntityId> {
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let main = BranchId("main".into());
    let faces = {
        let home = open_profiled(location, import_budget(), profile, true, execution);
        let (_, faces, _) =
            build_high_degree_vertex(home.home.relational().runtime(), execution, &main);
        home.home.checkpoint(execution).unwrap();
        crate::durable_run::world::close(home, execution);
        faces
    };
    let home = open_profiled(location, budget, profile, false, execution);
    let before = member_reads(&home);
    commit(
        home.home.relational().runtime(),
        execution,
        &main,
        crate::batches::update(faces[FIRST_EDIT], 1),
    );
    eprintln!(
        "CAD local edit: first edit read {} cold members",
        member_reads(&home) - before
    );
    if tight {
        assert_bounded(&home, "first edit");
    }
    home.home.checkpoint(execution).unwrap();
    if tight {
        assert_bounded(&home, "checkpoint");
    }
    crate::durable_run::world::close(home, execution);
    let home = open_profiled(location, budget, profile, false, execution);
    if tight {
        assert_bounded(&home, "reopen");
    }
    let before = member_reads(&home);
    commit(
        home.home.relational().runtime(),
        execution,
        &main,
        crate::batches::update(faces[SECOND_EDIT], 2),
    );
    eprintln!(
        "CAD local edit: second edit read {} cold members",
        member_reads(&home) - before
    );
    if tight {
        assert_bounded(&home, "second edit");
    }
    // Crash: the second edit has no checkpoint; recovery replays it from WAL.
    drop(home);
    faces
}

fn faces_of(
    home: &WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    faces: &[EntityId],
) -> Vec<Option<String>> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    faces
        .iter()
        .map(|face| read_entity(runtime, execution, &main, *face))
        .collect()
}

#[test]
fn cad_face_edits_reseal_their_pages_through_checkpoint_reopen_and_wal_recovery_under_128_kib() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let faces = run(&dir.path().join("cad"), kernel_budget(), true, &execution);
    let reference_faces = run(
        &dir.path().join("reference"),
        import_budget(),
        false,
        &execution,
    );
    assert_eq!(faces, reference_faces, "both Homes allocate the same faces");

    // WAL recovery replays the second edit under the tight budget.
    let home = open_profiled(
        &dir.path().join("cad"),
        kernel_budget(),
        profile,
        false,
        &execution,
    );
    assert_bounded(&home, "WAL recovery");
    let probes = [FIRST_EDIT, SECOND_EDIT]
        .into_iter()
        .chain(UNTOUCHED)
        .map(|index| faces[index])
        .collect::<Vec<_>>();
    let tight_values = faces_of(&home, &execution, &probes);
    assert_bounded(&home, "point reads after recovery");
    crate::durable_run::world::close(home, &execution);

    let reference = open_profiled(
        &dir.path().join("reference"),
        import_budget(),
        profile,
        false,
        &execution,
    );
    let expected = faces_of(&reference, &execution, &faces);
    crate::durable_run::world::close(reference, &execution);
    assert_eq!(
        tight_values,
        probes
            .iter()
            .map(|face| expected[faces.iter().position(|other| other == face).unwrap()].clone())
            .collect::<Vec<_>>(),
        "edited and untouched faces read back exactly as in the warm reference"
    );
    assert!(
        expected[FIRST_EDIT] != expected[UNTOUCHED[0]]
            && expected[SECOND_EDIT] != expected[UNTOUCHED[0]]
            && expected[FIRST_EDIT] != expected[SECOND_EDIT],
        "the edits changed their faces: {expected:?}"
    );

    // Under the reference budget every resealed region readmits whole: its
    // content commitment, recomputed from all 768 rows, matches the digest
    // its page summaries compose to, and every face reads as the reference.
    let home = open_profiled(
        &dir.path().join("cad"),
        import_budget(),
        profile,
        false,
        &execution,
    );
    let runtime = home.home.relational().runtime();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    runtime
        .read_truth()
        .read_observation(&execution, &basis.observation())
        .expect("the whole model readmits from its layered leaves")
        .expect("the observation basis is current");
    drop(basis);
    assert_eq!(
        faces_of(&home, &execution, &faces),
        expected,
        "all 768 faces match the reference"
    );
    crate::durable_run::world::close(home, &execution);
}
