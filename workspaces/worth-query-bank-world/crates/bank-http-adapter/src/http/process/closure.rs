#![allow(
    clippy::result_large_err,
    reason = "A refused close hands back the genuine listener, mutation or Home owner without allocating on failure"
)]
//! Process failures retain the genuine listener, mutation or Home close owner.
use std::sync::Arc;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use crate::{
    AuthentikBankIdentity, BankHttpMutationContinuation, BankHttpServer, BankHttpServerClose,
    BankHttpServerCloseFailure,
};

type BankHome = worth_query_host::facade::WorthQueryApplicationHome<
    bank_domain::schema::BankSchema,
    bank_server::BankApplication,
>;
type BankHomeCloseRefused = worth_query_host::facade::WorthQueryApplicationHomeCloseRefused<
    bank_domain::schema::BankSchema,
    bank_server::BankApplication,
>;

pub(crate) enum BankHttpProcessCloseRefused {
    Installation {
        identity: Arc<AuthentikBankIdentity>,
        cause: std::io::Error,
    },
    Running {
        identity: Arc<AuthentikBankIdentity>,
        server: BankHttpServer,
        mutations: BankHttpMutationContinuation,
        cause: Box<dyn std::error::Error + Send + Sync>,
    },
    Workers {
        identity: Arc<AuthentikBankIdentity>,
        mutations: BankHttpMutationContinuation,
        failure: BankHttpServerCloseFailure,
    },
    Mutations {
        identity: Arc<AuthentikBankIdentity>,
        mutations: BankHttpMutationContinuation,
        close: BankHttpServerClose,
    },
    IdentityInUse(Arc<AuthentikBankIdentity>),
    Memory(bank_server::BankIdentityRuntime),
    Home(
        worth_query_host::facade::WorthQueryHomeClosePolicyRefused<BankHome, BankHomeCloseRefused>,
    ),
}

pub(super) async fn finish(
    identity: Arc<AuthentikBankIdentity>,
    mutations: BankHttpMutationContinuation,
    close: BankHttpServerClose,
    scope: &worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
) -> Result<(), BankHttpProcessCloseRefused> {
    if let Err(mutations) = mutations.finish().await {
        return Err(BankHttpProcessCloseRefused::Mutations {
            identity,
            mutations,
            close,
        });
    }
    // All listener and mutation workers are joined. Release their local callback
    // route at the graceful handoff; pending rail provenance remains World custody.
    drop(close);
    let identity = Arc::try_unwrap(identity).map_err(BankHttpProcessCloseRefused::IdentityInUse)?;
    let home = identity
        .into_runtime()
        .into_home()
        .map_err(BankHttpProcessCloseRefused::Memory)?;
    let policy = home
        .primary_graph()
        .installed_execution_policy()
        .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, scope))
        .map_err(BankHttpProcessCloseRefused::Home)?
        .reclaim();
    Ok(())
}

impl std::fmt::Debug for BankHttpProcessCloseRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for BankHttpProcessCloseRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Installation { cause, .. } => write!(f, "Bank listener installation: {cause}"),
            Self::Running { cause, .. } => write!(f, "Bank process retained live service: {cause}"),
            Self::Workers { failure, .. } => failure.fmt(f),
            Self::Mutations { .. } => {
                f.write_str("Bank mutation worker finish refused; continuation retained")
            }
            Self::IdentityInUse(_) => f.write_str("Bank Home still has an HTTP identity borrower"),
            Self::Memory(_) => f.write_str("Bank process requires an owned Directory Home"),
            Self::Home(refusal) => write!(f, "Bank Home close refused. {refusal}"),
        }
    }
}
impl std::error::Error for BankHttpProcessCloseRefused {}
