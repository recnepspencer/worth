//! An authored action can use output readers before the family is demanded.
use super::{edit::*, producer::*, schema::*, *};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::*, WorthQueryAction};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member, program, principal_only,
    input = ObserveSetValue, operation = ObserveSetOp, binding = ObserveSetBinding, delivery = SetObserved,
    result = UnitApplicationValueBinding, decision = Target<Input>,
    access(
        read_entities: [Input, OutputSet, OutputItem];
        read_fields: [InputRow::COL.id, InputRow::COL.value, ItemRow::COL.value];
        writes: [InputRow::COL.value];
    )
)]
pub struct ObserveSet {
    #[worth_query(scope = InputRow::COL.id)]
    pub id: u64,
    pub expected: u64,
}

pub struct ObserveSetHandler;
impl OperationHandler<Schema, ObserveSetBinding> for ObserveSetHandler {
    fn decide(
        &self,
        input: &ObserveSet,
        reader: &mut DecisionReader<'_, '_, '_, Schema, ObserveSetBinding>,
    ) -> Result<Target<Input>, Failure> {
        let source = reader
            .resolve_entity(InputRow::COL.id, input.id)
            .map_err(execution)?;
        let WorthQueryCurrentOutputSelection::Unique(current) = reader
            .current_output::<OutputFamily, _>(&source)
            .map_err(execution)?
        else {
            panic!("the current set is already published");
        };
        let prior = reader
            .prior_output_preserved_or_created::<RefreshSetBinding, PreservedSet, CreateSetBinding, CreatedSet>()
            .map_err(execution)?;
        assert_eq!(current, prior);
        let items = if input.expected == BASELINE {
            reader
                .prior_output_family::<CreateSetBinding, CreatedItems>()
                .map_err(execution)?
                .into_iter()
                .map(|item| item.into_identity())
                .collect::<Vec<_>>()
        } else {
            reader
                .prior_output_family::<RefreshSetBinding, PreservedItems>()
                .map_err(execution)?
                .into_iter()
                .map(|item| item.into_identity())
                .collect::<Vec<_>>()
        };
        assert_eq!(items.len(), 6);
        for item in items {
            assert_eq!(
                reader.field(&item, ItemRow::COL.value).map_err(execution)?,
                Some(input.expected)
            );
        }
        reader
            .field(&source, InputRow::COL.value)
            .map_err(execution)?;
        reader.mutation_target(&source).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &ObserveSet,
        source: Target<Input>,
        writer: &mut CandidateWriter<'_, Schema, ObserveSetBinding>,
    ) -> Result<(), Failure> {
        let source = writer.projected_entity(&source).map_err(execution)?;
        writer
            .write_field(&source, InputRow::COL.value, input.expected + 1)
            .map_err(execution)
    }
}

#[test]
fn operation_readers_select_the_owned_output_immediately_after_reopen() {
    read_before_demand(true);
}

#[test]
fn operation_readers_select_the_restored_owned_output_immediately_after_undo() {
    read_before_demand(false);
}

fn read_before_demand(reopen: bool) {
    let directory = worth_harness::tooling::fixture_path::unique_path("owned-output-readers");
    let clock = WorthQueryAdmissionClock::system();
    let mut home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    edit_and_publish(&home, &session, BASELINE);
    edit_and_publish(&home, &session, CHANGED);
    let expected = if reopen {
        drop(session);
        drop(home);
        home = open(&directory, &clock);
        CHANGED
    } else {
        undo_edit(&session);
        drop(session);
        BASELINE
    };
    let session = home.local_session(local_principal(), &clock).unwrap();
    session
        .run(ObserveSet {
            id: INPUT,
            expected,
        })
        .expect("the authored operation reads the selected output");
    assert_items(&session, expected);
    drop(session);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}
