//! Exact record grants and both target lifecycles through a running Home.
use super::{open, schema::*, session, NotebookSchema};
use crate::test_directory::TestDirectory;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::fragment::RecordSelection, WorthQueryAction};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestMutationDenial as Request,
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure,
        MutationHandlerExecutionDenial as Handler, OperationHandler,
        WorthQueryApplicationAttemptDenial as Denial,
        WorthQueryApplicationAttemptDenialKind as Kind, WorthQueryApplicationEntityKey,
        WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
    },
    WorthQuerySessionRunDenial as Run,
};

type Target = WorthQueryInvariantMutationTarget<NotebookSchema, Note>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member, program,
    decision = Option<Target>,
    access(
        creates: [Note];
        reads_records: [NoteFacts];
        init_records: [NoteRow];
        write_records: [NoteRow];
        writes: [NoteRow::COL.id];
    )
)]
pub struct SaveNote {
    #[worth_query(scope = EditorRow::COL.id)]
    pub editor: u64,
    pub id: u64,
    pub priority: u64,
    pub label: Option<String>,
    pub source: Option<u64>,
    pub rekey: bool,
}

#[derive(Default)]
pub struct SaveNoteHandler;

impl OperationHandler<NotebookSchema, SaveNoteBinding> for SaveNoteHandler {
    fn decide(
        &self,
        input: &SaveNote,
        reader: &mut DecisionReader<'_, '_, '_, NotebookSchema, SaveNoteBinding>,
    ) -> Result<Option<Target>, Failure> {
        let Some(note) = reader.resolve_optional_entity(NoteRow::COL.id, input.id)? else {
            return Ok(None);
        };
        reader.field(&note, NoteRow::COL.priority)?;
        reader.field(&note, NoteRow::COL.label)?;
        Ok(Some(reader.mutation_target(&note)?))
    }

    fn build_candidate(
        &self,
        input: &SaveNote,
        note: Option<Target>,
        writer: &mut CandidateWriter<'_, NotebookSchema, SaveNoteBinding>,
    ) -> Result<(), Failure> {
        write_note(writer, input, note)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn write_note(
    writer: &mut CandidateWriter<'_, NotebookSchema, SaveNoteBinding>,
    input: &SaveNote,
    note: Option<Target>,
) -> Result<(), Denial> {
    let note = match note {
        Some(observed) => writer.projected_entity(&observed)?,
        None => {
            let key = WorthQueryApplicationEntityKey::new(input.id.to_string()).unwrap();
            let created = writer.create_entity(Note::reference(), key)?;
            writer.initialize_field(&created, NoteRow::COL.id, input.id)?;
            writer.initialize_optional_field(&created, NoteRow::COL.source, input.source)?;
            created
        }
    };
    writer.upsert_field(&note, NoteRow::WRITABLE_COLS.priority, input.priority)?;
    writer.upsert_optional_field(&note, NoteRow::WRITABLE_COLS.label, input.label.clone())?;
    if input.rekey {
        writer.upsert_field(&note, NoteRow::COL.id, input.id + 1)?;
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member, program,
    decision = Target,
    writes(NoteRow),
    access(
        creates: [Note];
        reads_records: [NoteFacts];
        init_records: [NoteRow];
    )
)]
pub struct InitializeNote {
    #[worth_query(scope = EditorRow::COL.id)]
    pub editor: u64,
    pub id: u64,
    pub priority: u64,
}

#[derive(Default)]
pub struct InitializeNoteHandler;

impl OperationHandler<NotebookSchema, InitializeNoteBinding> for InitializeNoteHandler {
    fn decide(
        &self,
        input: &InitializeNote,
        reader: &mut DecisionReader<'_, '_, '_, NotebookSchema, InitializeNoteBinding>,
    ) -> Result<Target, Failure> {
        let note = reader.resolve_entity(NoteRow::COL.id, input.id)?;
        reader.field(&note, NoteRow::COL.priority)?;
        Ok(reader.mutation_target(&note)?)
    }

    fn build_candidate(
        &self,
        input: &InitializeNote,
        note: Target,
        writer: &mut CandidateWriter<'_, NotebookSchema, InitializeNoteBinding>,
    ) -> Result<(), Failure> {
        let note = writer
            .projected_entity(&note)
            .map_err(HandlerExecutionDenial::new)?;
        // This marker alone cannot turn an installed initializer into an update grant.
        writer
            .upsert_field(&note, NoteRow::WRITABLE_COLS.priority, input.priority)
            .map_err(|cause| HandlerExecutionDenial::new(cause).into())
    }
}

fn effect_denial(denial: &Run<WorthQueryOperationBodyDenial>) -> &Denial {
    let Run::Request(request) = denial else {
        panic!("expected the handler's denial: {denial:?}");
    };
    let Request::Handler(Handler::Handler(cause)) = request.as_ref() else {
        panic!("expected the handler's denial: {denial:?}");
    };
    std::error::Error::source(cause)
        .and_then(|source| source.downcast_ref::<Denial>())
        .expect("the exact authoring denial")
}

#[test]
fn record_upsert_initializes_updates_and_refuses_rekeying_on_both_media() {
    let directory = TestDirectory::new("record-upsert");
    for path in [None, Some(directory.path())] {
        let home = open(path);
        let editor = session(&home, "editor");
        let read = |id| editor.query(ReadNote { id }).unwrap().remove(0);
        let mut command = SaveNote {
            editor: 1,
            id: 21,
            priority: 1,
            label: None,
            source: Some(47),
            rekey: false,
        };
        editor.run(command.clone()).unwrap();
        assert_eq!(
            read(21),
            NoteView {
                priority: 1,
                label: None,
                source: Some(47)
            }
        );

        command.priority = 2;
        command.label = Some(String::new());
        editor.run(command.clone()).unwrap();
        assert_eq!(
            read(21),
            NoteView {
                priority: 2,
                label: Some(String::new()),
                source: Some(47)
            }
        );

        command.priority = 3;
        command.label = None;
        editor.run(command.clone()).unwrap();
        assert_eq!(
            read(21),
            NoteView {
                priority: 3,
                label: None,
                source: Some(47)
            }
        );

        command.priority = 4;
        command.rekey = true;
        let denial = editor.run(command.clone()).unwrap_err();
        let cause = effect_denial(&denial);
        assert_eq!(cause.kind(), Kind::ImmutableKeyColumn);
        assert!(
            cause.subject().ends_with(NoteRow::COL.id.field()),
            "{cause:?}"
        );
        assert_eq!(
            read(21),
            NoteView {
                priority: 3,
                label: None,
                source: Some(47)
            }
        );

        let denial = editor
            .run(InitializeNote {
                editor: 1,
                id: 21,
                priority: 9,
            })
            .unwrap_err();
        assert_eq!(effect_denial(&denial).kind(), Kind::UndeclaredEffect);
        assert_eq!(read(21).priority, 3);

        command.id = 22;
        command.source = None;
        command.label = Some("draft".to_owned());
        command.rekey = false;
        editor.run(command).unwrap();
        assert_eq!(
            read(22),
            NoteView {
                priority: 4,
                label: Some("draft".to_owned()),
                source: None
            }
        );
    }
}
