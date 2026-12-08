mod attachment;
mod preferences;
mod review;
mod rotation;
mod schema;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::facade::application_schema::fragment::SecretInput;
use worth_query_decl::facade::{authentication::*, *};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    diagnostics::TransactionTapConfig, eligibility::WorthQueryEligibilityQuestion,
    primary_graph::WorthQueryApplicationPrincipalKey, worth_query_application_program,
    KeyManagementProvider, KeyVersion, KmsError, KmsScopeName, LocalSealedKmsProvider,
    SecretHomeOpenDenial, SecretRevealDenial, SecretRotationAuthorization, ZeroizingDek,
};
use worth_query_host::{Home, HomeConfig, InstallableProgram, Session};

use crate::test_directory::TestDirectory;
use preferences::AttachmentPreferences;
use schema::*;

const CANARY: &str = "vault court canary with unique plaintext";

worth_query_authentication_method!(VaultMethod);
worth_query_authentication_audience!(VaultAudience);
worth_query_principal_issuer!(VaultIssuer);
fixture_owner_authorization!(Writes for VaultSchema in Records, Account; SetTokenOp, SetAttachmentOp);

#[derive(Debug, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "vault",
    members(VaultContribution),
    global_fragments(rotation::KeyScopes, rotation::RotationContracts)
)]
pub struct VaultSchema;

worth_query_application_program! {
    pub program Vault for VaultSchema {
        identity: "vault.v1",
        contribution: VaultContribution {
            identity: "vault.v1.contribution",
            members: [Records, AccountBinding, Writes, ReadAccess],
        },
        feature: Tokens => VaultDefinition / VaultRuntime {
            identity: "vault.v1.feature",
            query(ReadTokenBinding) { definition: ReadTokenQuery::definition(); };
            action set_token(SetTokenBinding, SetTokenDelivery, SetTokenHandler) {};
            action set_attachment(SetAttachmentBinding, SetAttachmentDelivery, SetAttachmentHandler) {};
        }
    }
}

impl InstallableProgram for Vault {
    type Schema = VaultSchema;

    fn secret_rotation_authorization() -> Option<SecretRotationAuthorization<VaultSchema>> {
        SecretRotationAuthorization::global(
            rotation::RotationContext,
            rotation::RotateSecrets::reference(),
            rotation::ScopeRow::COL.key,
        )
    }

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<VaultSchema>> {
        use worth_query_host::facade::branches::BranchAuthorization;
        let owner = || {
            WorthQueryEligibilityQuestion::new(
                VaultContext,
                Read::reference(),
                AccountRow::COL.id,
                1,
            )
        };
        Some(
            BranchAuthorization::reading(owner())
                .staging_blobs(owner())
                .creating(owner())
                .merging(owner()),
        )
    }
}

#[derive(Default)]
struct ObservedProvider {
    unwraps: AtomicUsize,
    refuse_wrap: AtomicBool,
    local: Option<LocalSealedKmsProvider>,
}

impl ObservedProvider {
    fn with_key() -> Arc<Self> {
        Arc::new(Self {
            local: Some(LocalSealedKmsProvider::from_master_key([92; 32])),
            ..Self::default()
        })
    }
}

impl KeyManagementProvider for ObservedProvider {
    fn active_key_version(&self, scope: &KmsScopeName) -> Result<KeyVersion, KmsError> {
        self.local.as_ref().unwrap().active_key_version(scope)
    }

    fn wrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        dek: &ZeroizingDek,
    ) -> Result<Vec<u8>, KmsError> {
        if self.refuse_wrap.load(Relaxed) {
            return Err(KmsError::Unavailable);
        }
        self.local.as_ref().unwrap().wrap_dek(scope, version, dek)
    }

    fn unwrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<ZeroizingDek, KmsError> {
        self.unwraps.fetch_add(1, Relaxed);
        self.local
            .as_ref()
            .unwrap()
            .unwrap_dek(scope, version, wrapped)
    }
}

fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(VaultIssuer, subject).unwrap()
}

fn config() -> HomeConfig<'static, VaultSchema, Vault> {
    let build = ApplicationBuildIdentity::parse("56f48ea8-06e2-4acb-b959-faadcd306e3e").unwrap();
    HomeConfig::desktop_default(build)
        .with_global_initial_state(rotation::seed)
        .with_initial_state(|_, graph, installed| {
            let binding = installed
                .principal_binding(AccountBinding::reference())
                .unwrap();
            for (subject, id) in [("owner", 1_u64), ("reader", 2)] {
                graph.bind_principal(
                    &binding,
                    WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
                    id,
                    identity(subject),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
            }
            Ok(())
        })
}

fn session<'home>(home: &'home Home<Vault>, subject: &str) -> Session<'home, Vault> {
    let principal = WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        VaultAudience,
        VaultMethod,
        Duration::from_secs(60),
    )
    .unwrap();
    home.local_session(principal, &WorthQueryAdmissionClock::system())
        .unwrap()
}

fn authored(id: u64) -> SetToken {
    SetToken {
        actor: id,
        id,
        token: SecretInput::new(CANARY.to_owned()).unwrap(),
        revoke_secret: false,
    }
}

#[test]
fn reveal_requires_both_abilities_before_opening_key_custody() {
    let refused = Home::open_memory(config()).err().unwrap();
    use worth_query_host::facade::WorthQueryUserFacingRefusal;
    assert!(refused.user_summary().user_message().contains("HomeConfig::with_kms_provider"));
    assert_eq!(
        refused
            .home_refusal()
            .unwrap()
            .phase()
            .secret_custody_denial(),
        Some(SecretHomeOpenDenial::MissingKmsProvider),
    );
    let provider = ObservedProvider::with_key();
    let home = Home::open_memory(config().with_kms_provider(provider.clone())).unwrap();
    let owner = session(&home, "owner");
    let reader = session(&home, "reader");
    owner.run(authored(1)).unwrap();
    reader.run(authored(2)).unwrap();

    let ask = |id| {
        WorthQueryEligibilityQuestion::new(VaultContext, Read::reference(), AccountRow::COL.id, id)
    };
    let ordinary = reader.query(ReadToken { id: 2 }).unwrap().remove(0);
    assert_eq!(
        ordinary.token.as_ref().unwrap().summary().key_version,
        KeyVersion::new(1)
    );
    assert!(matches!(
        reader
            .secrets()
            .reveal_field(&ask(2), AccountRow::COL.token),
        Err(SecretRevealDenial::AccessDenied)
    ));
    assert!(matches!(
        owner.secrets().reveal_field(&ask(2), AccountRow::COL.token),
        Err(SecretRevealDenial::AccessDenied)
    ));
    assert_eq!(provider.unwraps.load(Relaxed), 0);

    let opened = owner
        .secrets()
        .reveal_field(&ask(1), AccountRow::COL.token)
        .unwrap();
    assert_eq!(opened.expose(), CANARY);
    assert_eq!(provider.unwraps.load(Relaxed), 1);
    for rendered in [
        format!("{ordinary:?}"),
        format!("{opened:?}"),
        opened.to_string(),
    ] {
        assert!(!rendered.contains(CANARY));
    }
    owner
        .run_with_key(
            SetToken {
                revoke_secret: true,
                ..authored(1)
            },
            &87,
        )
        .unwrap();
    assert!(matches!(
        owner.secrets().reveal_field(&ask(1), AccountRow::COL.token),
        Err(SecretRevealDenial::AccessDenied),
    ));
    assert_eq!(provider.unwraps.load(Relaxed), 1);
}

#[test]
fn directory_commit_and_reopen_preserve_only_the_sealed_payload() {
    let directory = TestDirectory::new("secret-custody");
    let provider = ObservedProvider::with_key();
    let open = || {
        Home::open_directory(
            directory.path(),
            config().with_kms_provider(provider.clone()),
        )
        .unwrap()
    };
    let home = open();
    let diagnostics = home.diagnostics();
    let tap = diagnostics
        .subscribe_transactions(
            TransactionTapConfig::bounded(8).unwrap().with_refusals(),
            || {},
        )
        .unwrap();
    let owner = session(&home, "owner");
    provider.refuse_wrap.store(true, Relaxed);
    let before = files(directory.path(), false);
    let refused = owner.run(authored(1)).unwrap_err();
    assert!(format!("{refused:?}").contains("KmsUnavailable"));
    assert!(
        files(directory.path(), false) == before,
        "a refused seal must leave no durable changes"
    );
    let refused_create = owner
        .run(SetToken {
            id: 3,
            ..authored(1)
        })
        .unwrap_err();
    assert!(format!("{refused_create:?}").contains("KmsUnavailable"));
    assert!(
        files(directory.path(), false) == before,
        "a refused creation must leave no durable changes"
    );
    provider.refuse_wrap.store(false, Relaxed);
    owner.run(authored(1)).unwrap();
    owner
        .run(SetToken {
            id: 3,
            ..authored(1)
        })
        .unwrap();
    let newly_created =
        WorthQueryEligibilityQuestion::new(VaultContext, Read::reference(), AccountRow::COL.id, 3);
    assert_eq!(
        owner
            .secrets()
            .reveal_field(&newly_created, AccountRow::COL.token)
            .unwrap()
            .expose(),
        CANARY
    );
    let batch = tap.drain_since(0);
    assert!(!batch.events.is_empty());
    assert!(!batch.refusals.is_empty());
    for rendered in [
        format!("{refused:?}"),
        format!("{batch:?}"),
        format!("{:?}", diagnostics.schema_catalog()),
        format!("{:?}", diagnostics.storage_health().unwrap()),
    ] {
        assert!(!rendered.contains(CANARY));
    }
    drop(tap);
    home.close_with(worth_query_host::facade::WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();

    let on_disk = files(directory.path(), true);
    assert!(!on_disk.is_empty());
    for (_, bytes) in on_disk {
        assert!(!bytes
            .windows(CANARY.len())
            .any(|window| window == CANARY.as_bytes()));
    }

    let reopened = open();
    let asker =
        WorthQueryEligibilityQuestion::new(VaultContext, Read::reference(), AccountRow::COL.id, 1);
    let owner = session(&reopened, "owner");
    assert_eq!(
        owner
            .secrets()
            .reveal_field(&asker, AccountRow::COL.token)
            .unwrap()
            .expose(),
        CANARY
    );
    assert_eq!(
        owner
            .secrets()
            .reveal_field(&newly_created, AccountRow::COL.token)
            .unwrap()
            .expose(),
        CANARY
    );
}

fn files(path: &Path, include_mutation_lock: bool) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(self::files(&path, include_mutation_lock));
        } else if include_mutation_lock || !path.ends_with("namespace/mutation.lock") {
            // The live Store holds an exclusive OS lock on its ownership file.
            let bytes = std::fs::read(&path).unwrap_or_else(|cause| panic!("{path:?}: {cause}"));
            files.push((path, bytes));
        }
    }
    files.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    files
}
