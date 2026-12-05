use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReading as Reading,
    },
};

use super::{schema::*, NotebookSchema};

#[derive(WorthQueryReading)]
#[worth_query(
    schema = NotebookSchema, identity = "notebook.priority.v1", scope = Note,
    root = NoteRow::COL.id, context = Desktop, reads(Note), stopped = String,
)]
pub(super) struct Priority;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = NotebookSchema, identity = "notebook.priority-twice.v1", scope = Note,
    root = NoteRow::COL.id, context = Desktop, operation = PriorityRead, stopped = String,
)]
pub(super) struct PriorityTwice;

type Reader<'a, 'b> = InspectProjectionReader<'a, 'b, NotebookSchema, PriorityRead>;
type NoteIdentity = WorthQueryInvariantEntityIdentity<NotebookSchema, Note>;
type Computed = Result<u64, WorthQueryManagedComputationDenial<String>>;

impl Reading<NotebookSchema> for Priority {
    type Observation = u64;
    type Value = u64;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_>,
        note: &NoteIdentity,
        (): &(),
    ) -> Result<u64, String> {
        reader
            .field(note, NoteRow::COL.priority)
            .ok_or_else(|| "priority unavailable".into())
    }

    fn compute(&self, priority: u64, _: &mut Checkpoint<'_>) -> Computed {
        Ok(priority)
    }
}

impl Reading<NotebookSchema> for PriorityTwice {
    type Observation = u64;
    type Value = u64;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_>,
        note: &NoteIdentity,
        parameters: &(),
    ) -> Result<u64, String> {
        Priority.observe(reader, note, parameters)
    }

    fn compute(&self, priority: u64, _: &mut Checkpoint<'_>) -> Computed {
        Ok(priority * 2)
    }
}

#[test]
fn a_home_installs_reading_members_and_their_shared_operation() {
    let home = super::open(None);
    let editor = super::session(&home, "editor");
    editor
        .run(Add {
            editor: 1,
            id: 11,
            priority: 3,
        })
        .unwrap();
    assert_eq!(*editor.read::<Priority>(&11, &()).unwrap(), 3);
    assert_eq!(*editor.read::<PriorityTwice>(&11, &()).unwrap(), 6);
    super::close(home);
}

#[test]
fn home_program_supplies_a_branch_authorization_hook() {
    let home = super::open(None);
    let limit = std::num::NonZeroUsize::new(8).unwrap();
    let editor = super::session(&home, "editor");
    let listed = editor.branches().list_branches(None, limit).unwrap();
    assert!(!listed.branches().is_empty());
    let reader = super::session(&home, "reader");
    assert!(reader.branches().list_branches(None, limit).is_err());
    super::close(home);
}

#[test]
fn subscribing_to_a_one_shot_query_names_the_live_contract_attribute() {
    use worth_query_host::facade::{
        application_entry::WorthQueryApplicationLiveOpenRequestDenial,
        primary_graph::WorthQueryApplicationLiveOpenDenialKind,
    };
    let home = super::open(None);
    let editor = super::session(&home, "editor");
    editor
        .run(Add {
            editor: 1,
            id: 11,
            priority: 3,
        })
        .unwrap();
    let Err(WorthQueryApplicationLiveOpenRequestDenial::Open(denial)) =
        editor.live().subscribe(ReadNote { id: 11 })
    else {
        panic!("the subscription should be refused for missing its live contract");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationLiveOpenDenialKind::LiveContractMissing
    );
    assert!(
        denial.to_string().contains("live = whole_result"),
        "{denial}"
    );
    super::close(home);
}
