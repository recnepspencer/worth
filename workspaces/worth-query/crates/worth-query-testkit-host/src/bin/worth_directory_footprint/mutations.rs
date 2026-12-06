use super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::UnitApplicationValueBinding, WorthQueryAction};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationEntityKey,
    WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type CollectionTarget = WorthQueryInvariantMutationTarget<DocumentSchema, Collection>;
type DocumentTarget = WorthQueryInvariantMutationTarget<DocumentSchema, Document>;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = DOCUMENTS, member, program,
    result = UnitApplicationValueBinding, decision = CollectionTarget,
    access(
        read_entities: [Collection];
        read_fields: [CollectionRow::COL.name];
        creates: [Document];
        writes: [DocumentRow::COL.id, DocumentRow::COL.revision, DocumentRow::COL.body];
        links: [CollectionDocuments];
    )
)]
pub struct IngestDocuments {
    #[worth_query(scope = CollectionRow::COL.name)]
    pub collection: String,
    pub first: u64,
    pub count: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = DOCUMENTS, member, program,
    result = UnitApplicationValueBinding, decision = Vec<DocumentTarget>,
    access(
        read_entities: [Document];
        read_fields: [DocumentRow::COL.id, DocumentRow::COL.revision, DocumentRow::COL.body];
        writes: [DocumentRow::COL.revision, DocumentRow::COL.body];
    )
)]
pub struct EditDocuments {
    #[worth_query(scope = CollectionRow::COL.name)]
    pub collection: String,
    pub first: u64,
    pub count: u64,
    pub revision: u64,
}

pub struct DocumentWriter;

impl OperationHandler<DocumentSchema, IngestDocumentsBinding> for DocumentWriter {
    fn decide(
        &self,
        input: &IngestDocuments,
        reader: &mut DecisionReader<'_, '_, '_, DocumentSchema, IngestDocumentsBinding>,
    ) -> Result<CollectionTarget, Failure> {
        let collection =
            reader.resolve_entity(CollectionRow::COL.name, input.collection.clone())?;
        Ok(reader.write_target(&collection)?)
    }

    fn build_candidate(
        &self,
        input: &IngestDocuments,
        collection: CollectionTarget,
        writer: &mut CandidateWriter<'_, DocumentSchema, IngestDocumentsBinding>,
    ) -> Result<(), Failure> {
        ingest(writer, input, collection)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn ingest(
    writer: &mut CandidateWriter<'_, DocumentSchema, IngestDocumentsBinding>,
    input: &IngestDocuments,
    collection: CollectionTarget,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let collection = writer.projected_entity(&collection)?;
    for id in input.first..input.first + input.count {
        let name = format!("document-{id}");
        let key = WorthQueryApplicationEntityKey::new(name.clone()).unwrap();
        let document = writer.create_entity_in_context(&collection, Document::reference(), key)?;
        writer.initialize_field(&document, DocumentRow::COL.id, id)?;
        writer.initialize_field(&document, DocumentRow::COL.revision, 0)?;
        writer.initialize_field(&document, DocumentRow::COL.body, body(id, 0))?;
        writer.link(
            CollectionDocuments::reference(),
            name,
            &collection,
            &document,
        )?;
    }
    Ok(())
}

impl OperationHandler<DocumentSchema, EditDocumentsBinding> for DocumentWriter {
    fn decide(
        &self,
        input: &EditDocuments,
        reader: &mut DecisionReader<'_, '_, '_, DocumentSchema, EditDocumentsBinding>,
    ) -> Result<Vec<DocumentTarget>, Failure> {
        (input.first..input.first + input.count)
            .map(|id| {
                let document = reader.resolve_entity(DocumentRow::COL.id, id)?;
                Ok(reader.write_target(&document)?)
            })
            .collect()
    }

    fn build_candidate(
        &self,
        input: &EditDocuments,
        documents: Vec<DocumentTarget>,
        writer: &mut CandidateWriter<'_, DocumentSchema, EditDocumentsBinding>,
    ) -> Result<(), Failure> {
        edit(writer, input, documents)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn edit(
    writer: &mut CandidateWriter<'_, DocumentSchema, EditDocumentsBinding>,
    input: &EditDocuments,
    documents: Vec<DocumentTarget>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    for (id, target) in (input.first..).zip(documents) {
        let document = writer.projected_entity(&target)?;
        writer.write_field(&document, DocumentRow::COL.revision, input.revision)?;
        writer.write_field(&document, DocumentRow::COL.body, body(id, input.revision))?;
    }
    Ok(())
}

pub(super) fn body(id: u64, revision: u64) -> String {
    use std::fmt::Write;

    let mut body = String::with_capacity(2560);
    write!(&mut body, "document-{id} revision-{revision} ").unwrap();
    if id == 1 {
        body.push_str(if revision == 0 {
            "sentinel "
        } else {
            "revised "
        });
    }
    let mut state = (id << 32 | revision).wrapping_add(1);
    while body.len() < 1024 + (id as usize % 16) * 96 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        write!(&mut body, "word{:03x} ", (state >> 32) & 4095).unwrap();
    }
    body
}
