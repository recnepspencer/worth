use std::{path::Path, time::Duration};

use http::{HeaderValue, Method};
use serde::{Deserialize, Serialize};
use worth_http::facade::{
    HttpActionRoute, HttpAuthentication, HttpExtract, HttpInput, HttpLimits, JsonBodyExtractor,
    MultipartInput, MultipartPartLimits, PathExtractor, ProblemDetails, ResumableUploadLimits,
    WorthHttpRouter,
};
use worth_query_decl::facade::{application_schema::UnitApplicationValueBinding, WorthQueryAction};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
        },
        blobs::StagedBlobId,
        branches::BranchAuthorization,
        eligibility::WorthQueryEligibilityQuestion,
        primary_graph::{
            CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure,
            OperationHandler, WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
        },
        WorthQueryOwnedSession,
    },
    Home,
};

use super::{
    local_principal,
    program::{open_with_assets, Audience, Documents, MethodIdentity},
    schema::*,
    Server, TokenVerifier,
};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    input = ChangeAssetInput, operation = ChangeAssetOp, binding = ChangeAssetBinding,
    delivery = AssetChanged, result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<DocumentSchema, Document>,
    program, principal_only,
    access(
        read_entities: [Document];
        reads_records: [DocumentFacts];
        writes: [DocumentRow::COL.revision];
        writes_optional_records: [DocumentRow::COL.asset];
        deletes: [Document];
    )
)]
pub struct ChangeAsset {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub revision: u64,
    pub staging: Option<[u8; 32]>,
    pub refuse: bool,
}

impl HttpActionRoute<ChangeAsset> for Documents {}

pub struct ChangeAssetHandler;

impl OperationHandler<DocumentSchema, ChangeAssetBinding> for ChangeAssetHandler {
    fn decide(
        &self,
        input: &ChangeAsset,
        reader: &mut DecisionReader<'_, '_, '_, DocumentSchema, ChangeAssetBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentSchema, Document>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        let entity = reader
            .resolve_entity(DocumentRow::COL.document, input.document)
            .map_err(execution)?;
        if input.staging.is_none() {
            reader
                .entity(&entity, Document::reference())
                .map_err(execution)?;
        }
        reader.write_target(&entity).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &ChangeAsset,
        decision: WorthQueryInvariantMutationTarget<DocumentSchema, Document>,
        writer: &mut CandidateWriter<'_, DocumentSchema, ChangeAssetBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let target = writer.projected_entity(&decision).map_err(execution)?;
        if let Some(staging) = input.staging {
            writer
                .write_field(&target, DocumentRow::COL.revision, input.revision)
                .map_err(execution)?;
            let pending = writer
                .attach_staged_blob(StagedBlobId::from_bytes(staging), DocumentRow::COL.asset)
                .map_err(execution)?;
            writer.write_blob(&target, pending).map_err(execution)?;
        } else {
            writer
                .delete_entity(Document::reference(), &target)
                .map_err(execution)?;
        }
        if input.refuse {
            return Err(HandlerFailure::domain_refusal(
                "asset_refused",
                "The asset was refused",
            ));
        }
        Ok(())
    }
}

fn execution(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

pub(super) fn authorization() -> BranchAuthorization<DocumentSchema> {
    let ability = Read::reference();
    BranchAuthorization::reading(WorthQueryEligibilityQuestion::new(
        Author,
        ability,
        DocumentRow::COL.document,
        1,
    ))
    .staging_blobs(WorthQueryEligibilityQuestion::new(
        Author,
        ability,
        DocumentRow::COL.document,
        2,
    ))
}

struct DocumentKey;
impl HttpExtract<u64> for DocumentKey {
    const READS_BODY: bool = false;

    fn extract(&self, input: HttpInput<'_>) -> Result<u64, ProblemDetails> {
        input
            .path_parameters()
            .next()
            .and_then(|(_, value)| value.parse().ok())
            .ok_or_else(ProblemDetails::bad_request)
    }
}

pub(crate) type Owner = WorthQueryOwnedSession<DocumentSchema, Documents>;

pub(crate) fn open(path: Option<&Path>) -> Home<Documents> {
    open_with_assets(path)
}

pub(crate) fn owner(home: &Home<Documents>) -> Owner {
    home.local_session(local_principal(), home.clock())
        .unwrap()
        .into_owned()
}

pub(crate) use super::schema::DocumentRow as AssetRow;

pub(crate) fn server(home: Home<Documents>, limits: MultipartPartLimits) -> Server {
    let router = WorthHttpRouter::builder()
        .route_multipart_action(
            Method::POST,
            "/assets",
            limits,
            |parts: MultipartInput<'_>| {
                let mut command: ChangeAsset = JsonBodyExtractor.extract(parts.command)?;
                command.staging = Some(parts.files[0].staging.object_bytes());
                Ok(command)
            },
        )
        .route_action::<ChangeAsset, _>(Method::POST, "/attach", JsonBodyExtractor)
        .route_query::<ReadDocument, _>(Method::GET, "/documents/{document}", PathExtractor)
        .route_blob_download(
            "/assets/{document}",
            DocumentRow::COL.document,
            DocumentRow::COL.asset,
            DocumentKey,
            HeaderValue::from_static("application/octet-stream"),
        )
        .mount_resumable_uploads("/uploads", ResumableUploadLimits::default())
        .build()
        .unwrap();
    Server::builder(home, router)
        .with_limits(HttpLimits {
            request_timeout: Duration::from_secs(300),
            ..HttpLimits::default()
        })
        .with_authentication(HttpAuthentication::new(
            TokenVerifier,
            WorthQueryAuthenticationAudience::of(Audience),
            WorthQueryAuthenticationMethod::of(MethodIdentity),
        ))
        .build()
        .unwrap()
}
