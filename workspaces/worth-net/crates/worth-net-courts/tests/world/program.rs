use std::{path::Path, sync::Arc};

use worth_query_decl::facade::authentication::*;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_installation::ApplicationBuildIdentity,
        branches::BranchAuthorization,
        eligibility::WorthQueryEligibilityQuestion,
        primary_graph::{
            WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
            WorthQueryApplicationRelationSeed, WorthQueryExternalEffectTransport,
        },
        worth_query_application_program, LocalSealedKmsProvider, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

use super::inbound_notice::{NoticeEffectRegistration, SendNoticeHandler};
use super::private_document::*;
use super::schema::*;
use super::streaming::{DocumentRuntime, ObservedDocuments};

worth_query_decl::facade::worth_query_principal_issuer!(pub Issuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub Audience);
worth_query_decl::facade::worth_query_authentication_method!(pub MethodIdentity);

worth_query_application_program! {
    pub program Documents for DocumentSchema {
        identity: "worth.http.court.program.v1",
        contribution: DocumentContribution {
            identity: "worth.http.court.contribution.v1",
            members: [Records, Author, RestrictedAccess, SecretAccess, NoticeEffectRegistration],
        },
        feature_definition: ObservedDocuments,
    }
}

impl InstallableProgram for Documents {
    type Schema = DocumentSchema;
}

pub(crate) fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, subject).unwrap()
}

pub(super) fn open(directory: Option<&Path>, hidden_document: bool) -> Home<Documents> {
    open_documents(directory, hidden_document, false)
}

pub(super) fn open_documents(
    directory: Option<&Path>,
    hidden_document: bool,
    grant: bool,
) -> Home<Documents> {
    open_with_documents(
        directory,
        if hidden_document { 2 } else { 1 },
        u64::from(grant),
    )
}

pub(crate) fn open_with_documents(
    directory: Option<&Path>,
    last_document: u64,
    writers: u64,
) -> Home<Documents> {
    open_on_clock(
        directory,
        last_document,
        writers,
        WorthQueryAdmissionClock::system(),
    )
}

pub(super) fn open_on_clock(
    directory: Option<&Path>,
    last_document: u64,
    writers: u64,
    clock: WorthQueryAdmissionClock,
) -> Home<Documents> {
    open_program(directory, last_document, writers, clock, false, None)
}

pub(super) fn open_with_assets(directory: Option<&Path>) -> Home<Documents> {
    open_program(
        directory,
        2,
        1,
        WorthQueryAdmissionClock::system(),
        true,
        None,
    )
}

pub(crate) fn open_with_notice_transport(
    directory: &Path,
    transport: Arc<dyn WorthQueryExternalEffectTransport>,
) -> Home<Documents> {
    open_program(
        Some(directory),
        1,
        0,
        WorthQueryAdmissionClock::system(),
        false,
        Some(transport),
    )
}

fn open_program(
    directory: Option<&Path>,
    last_document: u64,
    writers: u64,
    clock: WorthQueryAdmissionClock,
    media: bool,
    transport: Option<Arc<dyn WorthQueryExternalEffectTransport>>,
) -> Home<Documents> {
    let build = ApplicationBuildIdentity::parse("a92d09e9-c13f-4488-a220-8ff8ddf57f98").unwrap();
    let config = WorthQueryHomeConfig::new(
        build,
        (DocumentRuntime::new(
            SetDocumentSecretHandler,
            SendNoticeHandler,
            super::media::ChangeAssetHandler,
        ),),
    )
    .with_clock(clock)
    .with_kms_provider(Arc::new(LocalSealedKmsProvider::from_master_key([92; 32])))
    .with_global_initial_state(|state| {
        state.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Directory::reference(),
                WorthQueryApplicationEntityKey::new("writers").unwrap(),
            )
            .field(DirectoryRow::COL.directory_id, "writers".to_owned()),
        )?;
        for (subject, id) in [("writer", 1), ("visitor", 2)] {
            accounts::seed_principal(
                state,
                "writers",
                subject,
                id,
                identity(subject),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
        }
        Ok(())
    })
    .with_initial_state(move |_, graph, _| {
        for id in 1..=2_u64 {
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    BranchWriter::reference(),
                    WorthQueryApplicationEntityKey::new(format!("branch-writer-{id}")).unwrap(),
                )
                .field(BranchWriterRow::COL.writer_id, id),
            )?;
        }
        for id in 1..=last_document {
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Document::reference(),
                    WorthQueryApplicationEntityKey::new(format!("document-{id}")).unwrap(),
                )
                .field(DocumentRow::COL.document, id)
                .field(DocumentRow::COL.revision, 0)
                .field(DocumentRow::COL.private_revision, 0),
            )?;
        }
        for id in 1..=writers {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                AllowedWriter::reference(),
                if id == 1 && writers == 2 {
                    "operator-grant"
                } else {
                    "document-allowed-writer"
                },
                WorthQueryApplicationEntityKey::new("document-1").unwrap(),
                WorthQueryApplicationEntityKey::new(format!("branch-writer-{id}")).unwrap(),
            ))?;
        }
        if media {
            for id in 1..=2 {
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                    AllowedWriter::reference(),
                    format!("staging-writer-{id}"),
                    WorthQueryApplicationEntityKey::new("document-2").unwrap(),
                    WorthQueryApplicationEntityKey::new(format!("branch-writer-{id}")).unwrap(),
                ))?;
            }
        }
        Ok(())
    });
    let config = if media {
        use worth_query_host::facade::storage::{StorageBudgetConfig, StorageBudgetEnvelope};
        let budget = StorageBudgetEnvelope::validate(StorageBudgetConfig {
            frame_cache_bytes: 16 << 20,
            ..StorageBudgetConfig::DEFAULT
        })
        .unwrap();
        config
            .with_storage_budget(budget)
            .with_branch_authorization(super::media::authorization())
    } else if writers == 2 {
        let authority = || {
            WorthQueryEligibilityQuestion::new(
                Author,
                Read::reference(),
                DocumentRow::COL.document,
                1,
            )
        };
        config.with_branch_authorization(
            BranchAuthorization::reading(authority()).creating(authority()),
        )
    } else {
        config
    };
    let config = match transport {
        Some(transport) => config.with_external_effect_transport(transport),
        None => config,
    };
    match directory {
        Some(directory) => Home::open_directory(directory, config),
        None => Home::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("documents Home opens: {denial:?}"))
}
