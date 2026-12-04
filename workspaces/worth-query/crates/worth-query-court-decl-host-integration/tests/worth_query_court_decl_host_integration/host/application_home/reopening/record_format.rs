//! Directory Home recovers committed Native envelopes or identifies their required format.
use super::{checkpoint_capture, fixture, opening_failed};
mod transition;
use std::collections::BTreeMap;
use std::path::Path;
use worth_query_decl::facade::{
    application_schema::{fragment::Scalar, *},
    authentication::*,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_principal_issuer, worth_query_structured_value_binding, worth_query_value_binding,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity,
    checkpoint_recovery::{RecoveryFailureClass, RelationalRecoveryStop},
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryApplicationPrincipalKey, WorthQueryOperationBodyDenial,
        WorthQueryPrimaryGraphInstallationDenialKind,
    },
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};

worth_query_principal_issuer!(DirectoryIssuer);

const RECORD: BoundaryProtocolIdentity = BoundaryProtocolIdentity::new("court.retained-document");
const ORIGINAL: &str = r#"{"format":1,"text":"committed record"}"#;

macro_rules! application {
    ($module:ident, $version:literal, $program:literal) => {
        mod $module {
            use super::*;

            #[derive(Debug, WorthValue)]
            #[worth_value(crate = "worth_query_decl::facade::application_schema")]
            pub struct Codec {
                format: u32,
                text: String,
            }

            #[derive(Clone, Debug)]
            pub struct Document(String);

            impl Codec {
                fn seal(decoded: Self, raw: &str) -> Result<Document, ValueCodecDenial> {
                    if decoded.format != $version {
                        return Err(ValueCodecDenial::UnsupportedVersion {
                            expected: $version,
                            observed: decoded.format,
                        });
                    }
                    Ok(Document(raw.to_owned()))
                }
            }

            impl CanonicalDocumentCodec for Codec {
                type Document = Document;
                const FORMAT: CanonicalRecordFormat = CanonicalRecordFormat {
                    record: RECORD,
                    version: BoundaryProtocolVersion::new($version),
                };
                const BOUNDS: ValueDecodeBounds = ValueDecodeBounds::wire_bytes(256);
                fn encoded(document: &Document) -> &str {
                    &document.0
                }
                fn read(raw: &str) -> Result<Document, ValueCodecDenial> {
                    Self::seal(decode_canonical_value(raw, Self::BOUNDS)?, raw)
                }
                fn read_admitted(
                    raw: &str,
                    admission: &mut ValueDecodeAdmission<'_>,
                ) -> Result<Document, ValueCodecDenial> {
                    Self::seal(
                        decode_canonical_value_with_admission(raw, Self::BOUNDS, admission)?,
                        raw,
                    )
                }
            }

            worth_query_value_binding!(pub CodecBinding for Document {
                identity: "court.value.document", native_envelope: Codec,
            });
            worth_query_native_scalar_bindings!(pub Codecs);
            impl Scalar<Document> for Codecs {
                type Binding = CodecBinding;
            }

            #[derive(Clone, Copy, WorthQuerySchema)]
            #[worth_query(schema, owner = "worth.query.record-format", name = "documents", members(Contribution))]
            pub struct Schema;

            #[derive(Clone, Copy, WorthQuerySchema)]
            #[worth_query(fragment, bindings = Codecs, members(Entry, Agent, Identity))]
            pub struct Records;

            impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
                type Binding = WorthQueryExternalPrincipalIdentityBinding;
                const WRITABLE: bool = false;
            }
            impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
                type Binding = WorthQueryPrincipalMappingStatusBinding;
            }

            #[derive(Clone, Copy, WorthQuerySchema)]
            #[worth_query(entity, aspects(AgentFacts), reference(Schema, Records))]
            pub struct Agent;

            #[derive(Clone, Copy, WorthQuerySchema)]
            #[worth_query(entity, aspects(IdentityFacts), relations(MapsToAgent), reference(Schema, Records))]
            pub struct Identity;

            #[derive(WorthQueryRelation)]
            #[worth_query(to = Agent, from = Identity, reference(Schema, Records))]
            pub struct MapsToAgent;

            #[derive(WorthQueryRecord)]
            #[worth_query(bindings = Codecs, aspect = AgentFacts, fragment = Records, entity = Agent)]
            pub struct AgentRow {
                #[worth_query(equality, read_only)]
                pub number: u64,
            }

            #[derive(WorthQueryRecord)]
            #[worth_query(bindings = Codecs, aspect = IdentityFacts, fragment = Records, entity = Identity)]
            pub struct IdentityRow {
                #[worth_query(equality)]
                pub identity: WorthQueryExternalPrincipalIdentity,
                #[worth_query(equality)]
                pub status: WorthQueryPrincipalMappingStatus,
            }

            worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
                identity: "court.record-format.denial.v1",
            });

            worth_query_principal_binding! {
                pub Principal in Schema, mapping Identity => Agent {
                    identity: IdentityRow::COL.identity,
                    status: IdentityRow::COL.status,
                    target: MapsToAgent,
                    principal: AgentRow::COL.number,
                }
                context pub Desktop {
                    idempotency: u64 = "court.record-format.idempotency.v1",
                    denial: BodyDenial,
                }
            }

            #[derive(Clone, Copy, WorthQuerySchema)]
            #[worth_query(entity, aspects(Facts), reference(Schema, Records))]
            pub struct Entry;

            #[derive(WorthQueryRecord)]
            #[worth_query(bindings = Codecs, aspect = Facts, fragment = Records, entity = Entry)]
            pub struct Row {
                pub document: Document,
            }

            worth_query_application_program! {
                pub program Program for Schema {
                    identity: $program,
                    contribution: Contribution {
                        identity: "court.record-format.contribution.v1",
                        members: [Records, Principal],
                    },
                    feature: Feature => Definition / Runtime {
                        identity: "court.record-format.feature.v1",
                    }
                }
            }

            pub type Home = WorthQueryApplicationHome<Schema, Program>;
        }
    };
}

application!(original, 1, "court.record-format.program.v1");
application!(required, 2, "court.record-format.program.v2");
application!(later, 3, "court.record-format.program.v3");

#[test]
fn directory_reopen_refuses_incompatible_committed_record_before_rewriting_source() {
    let directory = fixture::location();
    let build = ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap();
    let lease = checkpoint_capture::lease(128 << 20);
    let request = worth_execution::ExecutionRequest::leased(&lease);
    let writer = open_original(directory.clone(), build);
    assert_eq!(
        writer
            .runtime()
            .runtime()
            .publication()
            .policy_entity_count(),
        1
    );
    let selected = writer.checkpoint(&request).unwrap();
    assert!(selected.covered().0 > 0);
    writer
        .close(&request)
        .unwrap_or_else(|refused| opening_failed("format one close", &refused))
        .reclaim();

    let source = directory_bytes(&directory);
    let refused = required::Home::open_directory(
        directory.clone(),
        WorthQueryHomeConfig::new(build, (required::Runtime::new(),))
            .with_initial_state(|_, _, _| panic!("an existing checkpoint cannot initialize")),
    )
    .err()
    .expect("format two must refuse the format-one Home")
    .into_home_refusal()
    .unwrap_or_else(|refused| opening_failed("format two Home admission", &refused));
    assert!(refused.transition_required().is_some());
    let denial = refused
        .phase()
        .checkpoint_recovery_denial()
        .unwrap_or_else(|| opening_failed("missing typed checkpoint recovery refusal", &refused));
    assert_eq!(
        denial.kind(),
        WorthQueryPrimaryGraphInstallationDenialKind::CheckpointRecoveryRejected
    );
    let Some(RelationalRecoveryStop::Durability(error)) = denial.native_recovery_cause() else {
        panic!("the original Native durability cause must survive: {denial:?}");
    };
    assert_eq!(
        error.class,
        RecoveryFailureClass::RequiredRecordFormat {
            record: RECORD,
            found: BoundaryProtocolVersion::new(1),
            required: BoundaryProtocolVersion::new(2),
        },
    );
    drop(refused);
    let after_refusal = directory_bytes(&directory);
    assert!(
        after_refusal.keys().eq(source.keys()),
        "retained files changed"
    );
    for (path, before) in source {
        assert!(after_refusal[&path] == before, "refusal rewrote {path:?}");
    }

    let reopened = original::Home::open_directory(
        directory.clone(),
        WorthQueryHomeConfig::new(build, (original::Runtime::new(),))
            .with_initial_state(|_, _, _| panic!("same-format reopen cannot initialize")),
    )
    .unwrap_or_else(|refused| opening_failed("same-format reopen", &refused));
    assert_eq!(
        reopened
            .runtime()
            .runtime()
            .publication()
            .policy_entity_count(),
        1
    );
    assert_eq!(
        reopened.inspect_checkpoint(&request).unwrap().journals[0].covered,
        selected.covered().0
    );
    reopened
        .close(&request)
        .unwrap_or_else(|refused| opening_failed("reopened close", &refused))
        .reclaim();
    std::fs::remove_dir_all(directory).unwrap();
}

fn directory_bytes(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn read(root: &Path, directory: &Path, files: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                read(root, &path, files);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                // Every physical open refreshes the live mutation lease.
                if relative != Path::new("namespace/mutation.lock") {
                    files.insert(relative.to_owned(), std::fs::read(path).unwrap());
                }
            }
        }
    }
    let mut files = BTreeMap::new();
    read(root, root, &mut files);
    files
}

fn open_original(directory: std::path::PathBuf, build: ApplicationBuildIdentity) -> original::Home {
    original::Home::open_directory(
        directory,
        WorthQueryHomeConfig::new(build, (original::Runtime::new(),))
            .with_initial_state(seed_original),
    )
    .unwrap_or_else(|refused| opening_failed("format one initialization", &refused))
}

fn seed_original(
    _: &worth_query_host::facade::application_contribution::WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &mut worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<
        original::Schema,
    >,
    schema: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
        original::Schema,
    >,
) -> Result<(), worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &schema
            .principal_binding(original::Principal::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("agent").unwrap(),
        1_u64,
        WorthQueryExternalPrincipalIdentity::new(DirectoryIssuer, "agent").unwrap(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            original::Entry::reference(),
            WorthQueryApplicationEntityKey::new("document").unwrap(),
        )
        .field(
            original::Row::COL.document,
            original::Codec::read(ORIGINAL).unwrap(),
        ),
    )
}
