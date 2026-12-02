//! A live resource keeps only its owning branch in custody, on Memory and Directory.
use super::*;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::product::WorthQueryApplicationProductBranchCloseDenial;

#[test]
fn a_resource_blocks_its_branch_close_and_leaves_a_sibling_free() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("resource-branch-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    blocks_its_branch_close(WorthQueryApplicationHomeLocation::MemoryOnly);
    blocks_its_branch_close(WorthQueryApplicationHomeLocation::Directory(path));
}

fn blocks_its_branch_close(location: WorthQueryApplicationHomeLocation) {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let contacts = Arc::new(Contacts::default());
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request_at(location, contacts.clone(), Arc::new(AtomicUsize::new(0)))
            .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("{}", refused.phase().detail()));
    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let session = home.session(&actor);
    let graph = home.primary_graph();
    let branches = session.branches();
    let main = session.branch();
    let [held, sibling] = ["resource-held", "resource-clear"].map(|name| {
        let at = branches.observe(main).unwrap().revision();
        branches
            .create_branch(main, &BranchName::new(name).unwrap(), at)
            .unwrap()
            .branch()
    });

    let inside = session.on_branch(held);
    let resources = inside.resources();
    let mut resource = resources
        .with_request(|request| {
            request
                .start::<Resource>(41)
                .unwrap_or_else(|_| panic!("the resource starts on its branch"))
        })
        .unwrap();
    assert_eq!(contacts.resource.input(0), 41);

    graph
        .with_execution_request_advancement(execution, |phase| {
            assert!(matches!(
                graph.on_branch(held).close(&phase),
                Err(WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled)
            ));
            graph.on_branch(sibling).close(&phase).unwrap();
        })
        .unwrap();

    resources.close_occurrence(&mut resource).unwrap();
    graph
        .with_execution_request_advancement(execution, |phase| {
            graph.on_branch(held).close(&phase).unwrap();
        })
        .unwrap();
    drop(inside);
    home.close(&execution).unwrap().reclaim();
}
