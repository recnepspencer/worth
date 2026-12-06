use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::RecordSelection as _, *},
    worth_query_identity, worth_query_structured_value_binding, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, ObservedTarget,
    OperationHandler, WorthQueryApplicationEntityKey, WorthQueryOperationBodyDenial,
};

use super::schema::*;

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

worth_query_structured_value_binding!(pub LookupResult for Option<u64> {
    identity: worth_query_identity!(KEYS, result)
});

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Operation {
    Read,
    Insert(u64),
    Retire,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = Schema, context = Context, namespace = KEYS, member, program, principal_only,
    input = AccessInput, operation = AccessOp, binding = AccessBinding,
    delivery = Accessed, result = LookupResult, decision = Decision,
    access(
        read_entities: [Parent, Child];
        read_fields: [ParentRow::COL.id, ChildRow::COL.key, ChildRow::COL.value];
        reads_records: [ChildFacts];
        read_relations: [ChildOf];
        creates: [Child];
        writes_records: [ChildFacts];
        links: [ChildOf];
        unlinks: [ChildOf];
        deletes: [Child];
    )
)]
pub struct Access {
    #[worth_query(scope = ParentRow::COL.id)]
    pub parent: u64,
    pub key: u64,
    pub operation: Operation,
}

pub enum Decision {
    Read(Option<u64>),
    Insert(u64),
    Retire(ObservedTarget<Parent>, ObservedTarget<Child>),
}

pub struct Handler;

impl OperationHandler<Schema, AccessBinding> for Handler {
    fn decide(
        &self,
        input: &Access,
        reader: &mut DecisionReader<'_, '_, '_, Schema, AccessBinding>,
    ) -> Result<Decision, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let parent = view
            .resolve(
                ParentRow::COL.id.checked().map_err(execution)?,
                input.parent,
            )
            .map_err(execution)?;
        let child = view
            .owned_child_by_key(&parent, ChildOf, &input.key)
            .map_err(execution)?;
        Ok(match input.operation {
            Operation::Read => {
                let value = child
                    .map(|child| view.read(&child, ChildFacts, &mut |_, _| Ok(())))
                    .transpose()
                    .map_err(execution)?
                    .map(|row| row.value);
                Decision::Read(value)
            }
            Operation::Insert(value) => {
                assert!(child.is_none(), "the key is absent before insertion");
                Decision::Insert(value)
            }
            Operation::Retire => {
                let child = child.expect("the key has a child to retire");
                view.observe(&child).map_err(execution)?;
                view.relations_from(&child, ChildOf).map_err(execution)?;
                Decision::Retire(
                    view.target(&parent).map_err(execution)?,
                    view.target(&child).map_err(execution)?,
                )
            }
        })
    }

    fn build_candidate(
        &self,
        input: &Access,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, AccessBinding>,
    ) -> Result<Option<u64>, Failure> {
        match decision {
            Decision::Read(value) => return Ok(value),
            Decision::Insert(value) => {
                let parent = writer
                    .resolve_entity(ParentRow::COL.id, input.parent)
                    .map_err(execution)?;
                let name = WorthQueryApplicationEntityKey::new(format!("child-{}", input.key))
                    .map_err(execution)?;
                let child = writer
                    .create_entity_in_context(&parent, Child::reference(), name)
                    .map_err(execution)?
                    .for_fragment();
                let mut view = writer.fragment(Records).map_err(execution)?;
                let row = ChildRow {
                    key: input.key,
                    value,
                };
                view.write(&child, ChildFacts, &row, &mut |_, _| Ok(()))
                    .map_err(execution)?;
                view.link(&child, ChildOf, &parent.for_fragment())
                    .map_err(execution)?;
            }
            Decision::Retire(parent, child) => {
                let mut view = writer.fragment(Records).map_err(execution)?;
                let parent = view.target(&parent).map_err(execution)?;
                let child = view.target(&child).map_err(execution)?;
                view.unlink(&child, ChildOf, &parent).map_err(execution)?;
                view.delete(&child).map_err(execution)?;
            }
        }
        Ok(None)
    }
}
