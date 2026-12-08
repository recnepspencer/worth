use std::path::Path;

use worth_query_decl::facade::authentication::*;
use worth_query_host::{
    facade::{
        application_installation::ApplicationBuildIdentity,
        primary_graph::{WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed},
        worth_query_application_program, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

use super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(pub Issuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub Audience);
worth_query_decl::facade::worth_query_authentication_method!(pub MethodIdentity);

worth_query_application_program! {
    pub program Documents for DocumentSchema {
        identity: "worth.http.court.program.v1",
        contribution: DocumentContribution {
            identity: "worth.http.court.contribution.v1",
            members: [Records, Author, RestrictedAccess],
        },
        feature: DocumentFeature => DocumentDefinition / DocumentRuntime {
            identity: "worth.http.court.feature.v1",
            query(ReadDocumentBinding) { definition: ReadDocumentQuery::definition(); };
            query(ReadRestrictedBinding) { definition: ReadRestrictedQuery::definition(); };
            body_action(ChangeBinding, Changed) as ChangeAction { operation: change_operation(); };
        }
    }
}

impl InstallableProgram for Documents {
    type Schema = DocumentSchema;
}

pub(super) fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, subject).unwrap()
}

pub(super) fn open(directory: Option<&Path>, hidden_document: bool) -> Home<Documents> {
    let build = ApplicationBuildIdentity::parse("a92d09e9-c13f-4488-a220-8ff8ddf57f98").unwrap();
    let config = WorthQueryHomeConfig::new(build, (DocumentRuntime::new(),))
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
            for id in 1..=if hidden_document { 2 } else { 1 } {
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(
                        Document::reference(),
                        WorthQueryApplicationEntityKey::new(format!("document-{id}")).unwrap(),
                    )
                    .field(DocumentRow::COL.document, id)
                    .field(DocumentRow::COL.revision, 0),
                )?;
            }
            Ok(())
        });
    match directory {
        Some(directory) => Home::open_directory(directory, config),
        None => Home::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("documents Home opens: {denial:?}"))
}
