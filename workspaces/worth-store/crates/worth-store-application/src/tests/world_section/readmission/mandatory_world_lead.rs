use super::*;
use worth_store::physical_runtime::{
    OrderedJournalFollower, OrderedJournalFollowerFate, OrderedJournalFollowerRefusal,
    OrderedJournalLead,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

#[derive(Default)]
struct RefusingFollower {
    fate: std::sync::Mutex<Option<OrderedJournalFollowerFate>>,
}

impl OrderedJournalFollower for RefusingFollower {
    fn is_mandatory(&self) -> bool {
        true
    }

    fn follow(
        &self,
        _: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal> {
        Err(OrderedJournalFollowerRefusal {
            detail: "refuse the World lead".to_owned(),
        })
    }

    fn settle(&self, fate: OrderedJournalFollowerFate) {
        *self.fate.lock().unwrap() = Some(fate);
    }
}

#[test]
fn refused_world_lead_leaves_the_branches_journal_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = super::native_home(directory.path(), &execution);
    let (builder, bridge, signal, _attachment) = super::recipe(&home, &execution);
    let world = super::super::readmit_attached_world(&home, builder, bridge, &execution).unwrap();
    let native = home.relational().runtime();
    let (_, native_basis) = native
        .observe_branch(&native.main_branch_identity())
        .unwrap();
    let source = signal.source_port();
    let branches = source.branches().unwrap();
    assert_eq!(branches.len(), 1);
    let descriptor = source.observe(branches[0].0).unwrap();
    let signal_basis = source
        .readmit_descriptor(&descriptor)
        .unwrap()
        .basis()
        .clone();
    let serving = &home.context.serving;
    let name = OrderedJournalName::new("world.branches").unwrap();
    let journal = serving.ordered_journal(name).unwrap();
    let before = journal.head().unwrap();
    let follower = Arc::new(RefusingFollower::default());
    let _scope = serving.scope_journal_follower(name, follower.clone());

    let port = world.publication_port();
    let mut outcome = port.begin_durable_bootstrap_root(
        &execution,
        ProductBranchCreationIntent::named("primary").unwrap(),
        native_basis,
        signal_basis,
    );
    for _ in 0..8 {
        if !matches!(outcome, WorldDurableBootstrapOutcome::Pending) {
            break;
        }
        outcome = port.advance_durable_bootstrap_root(&execution);
    }
    assert!(matches!(outcome, WorldDurableBootstrapOutcome::Refused(_)));
    assert_eq!(journal.head().unwrap(), before);
    assert_eq!(
        *follower.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::ProvenNoEffect)
    );
}
