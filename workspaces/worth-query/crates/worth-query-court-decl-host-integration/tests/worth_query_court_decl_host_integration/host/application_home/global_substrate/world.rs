use std::{num::NonZeroUsize, path::Path};

use worth_query_decl::facade::{
    application_operation::ApplicationMutationFieldScope,
    application_schema::{ApplicationBindingContext, ApplicationEncodedScalarValue},
    authentication::{WorthQueryExternalPrincipalIdentity, WorthQueryPrincipalMappingStatus},
};
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_installation::ApplicationBuildIdentity,
    branches::{BranchAuthorization, BranchEntry, BranchName},
    domain::WorthQueryInstalledApplicationSchema,
    forks::ForkAuthorization,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryApplicationPrincipalKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
    WorthQueryHostSession,
};
use worth_query_host::{
    GlobalAction, GlobalFieldRead, GlobalInitialState, GlobalSnapshotReader, InstallableProgram,
};

use super::blobs::{AssetAttached, AttachAssetBinding, AttachAssetHandler};
use super::cross_branch::projection::GrantCommits;
use super::schema::{branched::*, global, SettingsSchema};
use worth_query_decl::facade::application_program::*;

worth_query_decl::facade::worth_query_principal_issuer!(CourtIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(CourtAudience);
worth_query_decl::facade::worth_query_authentication_method!(LocalProcess);

pub(super) const OWNER: &str = "owner";
pub(super) const BRANCH_ONLY: &str = "branch-only";
pub(super) const READER: &str = "reader";
pub(super) const BRANCH: &str = "b1";
pub(super) const PRIMARY: &str = "primary";
pub(super) const KEYS: [&str; 2] = ["left", "right"];
pub(super) const INITIAL: [u64; 2] = [1, 2];
pub(super) const WRITTEN: [u64; 2] = [11, 22];
const SUBJECTS: [(&str, u64); 3] = [(OWNER, 1), (BRANCH_ONLY, 2), (READER, 3)];

worth_query_application_program! {
    pub program SettingsProgram for SettingsSchema {
        identity: "worth.query.global.settings.program.v1",
        rules: ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationLocalRuleRef<SettingsSchema, SettingsFeature, GrantCommits>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleLeaf,
        >,
        contribution: SettingsContribution {
            identity: "worth.query.global.settings.branch.v1",
            members: [BranchRecords, BranchContext, BranchAccess],
        },
        feature: SettingsFeature => SettingsDefinition / SettingsRuntime {
            identity: "worth.query.global.settings.feature.v1",
            body_action(EnableGrantBinding, GrantChanged) as ChangeGrant {
                operation: grant_operation();
            };
            action attach_asset(AttachAssetBinding, AssetAttached, AttachAssetHandler) as AttachAssetAction {};
            invariant(GrantCommits) {
                definition: super::cross_branch::projection::definition();
                rule: super::cross_branch::projection::bind;
                configured: grant_projection: std::sync::Arc<super::cross_branch::projection::Projection>;
            };
        }
    }
}

impl InstallableProgram for SettingsProgram {
    type Schema = SettingsSchema;

    fn fork_authorization() -> Option<ForkAuthorization<SettingsSchema>> {
        let manages = || grant_question(ModifyGrant::reference(), KEYS[1]);
        Some(ForkAuthorization::forking(manages()).impersonating(manages()))
    }

    fn branch_authorization() -> Option<BranchAuthorization<SettingsSchema>> {
        let manages = || grant_question(ModifyGrant::reference(), KEYS[1]);
        Some(
            BranchAuthorization::reading(manages())
                .creating(manages())
                .deleting(manages())
                .merging(manages())
                .staging_blobs(manages()),
        )
    }
}

type Home = WorthQueryApplicationHome<SettingsSchema, SettingsProgram>;
pub(super) type Principal = WorthQueryAuthenticatedExternalPrincipal<SettingsSchema>;
pub(super) type Session<'a> = WorthQueryHostSession<'a, SettingsSchema, SettingsProgram>;
pub(super) type Reader<'call, 'home> =
    GlobalSnapshotReader<'call, 'home, SettingsSchema, SettingsProgram>;

pub(super) struct World {
    pub(super) home: Home,
    clock: WorthQueryAdmissionClock,
    pub(super) assets: AttachAssetHandler,
    /// The cross-branch projection this Home's commit rule judges with.
    pub(super) projection: std::sync::Arc<super::cross_branch::projection::Projection>,
    pub(super) reclaimed: super::cross_branch::projection::Reclaimed,
}

impl World {
    pub(super) fn open(path: Option<&Path>, initialize: bool) -> Self {
        Self::open_at(path, initialize, WorthQueryAdmissionClock::system())
    }

    pub(super) fn open_at(
        path: Option<&Path>,
        initialize: bool,
        clock: WorthQueryAdmissionClock,
    ) -> Self {
        Self::open_with_authorization(path, initialize, clock, None)
    }

    pub(super) fn open_with_authorization(
        path: Option<&Path>,
        initialize: bool,
        clock: WorthQueryAdmissionClock,
        authorization: Option<BranchAuthorization<SettingsSchema>>,
    ) -> Self {
        Self::open_configured(path, initialize, clock, authorization, false)
    }

    pub(super) fn open_with_projection(path: Option<&Path>, initialize: bool) -> Self {
        Self::open_configured(path, initialize, WorthQueryAdmissionClock::system(), None, true)
    }

    fn open_configured(
        path: Option<&Path>,
        initialize: bool,
        clock: WorthQueryAdmissionClock,
        authorization: Option<BranchAuthorization<SettingsSchema>>,
        install_projection: bool,
    ) -> Self {
        let assets = AttachAssetHandler::default();
        let (projection, reclaimed) = super::cross_branch::projection::declare();
        let config = WorthQueryHomeConfig::new(
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
            (SettingsRuntime::new(assets.clone(), projection.clone()),),
        )
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, schema| {
            assert!(initialize, "reopen must not seed the branched graph");
            seed_branch(graph, schema)
        })
        .with_global_initial_state(move |seed| {
            assert!(initialize, "reopen must not seed the global substrate");
            seed_global(seed)
        });
        let config = match authorization {
            Some(authorization) => config.with_branch_authorization(authorization),
            None => config,
        };
        let config = if install_projection {
            config.with_cross_branch_projection(&projection)
        } else {
            config
        };
        let home = match path {
            Some(path) => Home::open_directory(path, config),
            None => Home::open_memory(config),
        }
        .unwrap_or_else(|cause| panic!("open global settings Home at {path:?}: {cause:?}"));
        Self {
            home,
            clock,
            assets,
            projection,
            reclaimed,
        }
    }

    pub(super) fn scope(&self) -> WorthQueryRequestScope {
        WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            self.clock.clone(),
        )
    }

    pub(super) fn principal(&self, subject: &str) -> Principal {
        let admission = WorthQueryAuthenticationAdapterAdmission::new(
            WorthQueryAuthenticationAudience::of(CourtAudience),
            WorthQueryAuthenticationMethod::of(LocalProcess),
            self.clock.clone(),
        );
        let local = WorthQueryLocalProcessPrincipal::new(
            identity(subject),
            CourtAudience,
            LocalProcess,
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        admit_authentication_adapter(self.home.runtime().installed_schema(), admission, local)
            .unwrap()
            .authenticate_local(&self.scope())
            .unwrap()
    }

    pub(super) fn session(&self, subject: &str) -> Session<'_> {
        self.home.session(self.principal(subject))
    }

    pub(super) fn cut_branch(&self) -> BranchEntry {
        let owner = self.session(OWNER);
        let branches = owner.branches();
        let main = branches.observe(owner.branch()).unwrap();
        branches
            .create_branch(
                owner.branch(),
                &BranchName::new(BRANCH).unwrap(),
                main.revision(),
            )
            .expect("the existing main head can be forked")
    }

    pub(super) fn assert_branches(&self, expected: &[&str]) {
        let owner = self.session(OWNER);
        let page = owner
            .branches()
            .list_branches(None, NonZeroUsize::new(8).unwrap())
            .unwrap();
        let names: Vec<_> = page.branches().iter().map(BranchEntry::name).collect();
        assert_eq!(names, expected);
        assert!(page.next_after().is_none());
        let actual = self
            .home
            .branches()
            .installed_product_branches(&owner)
            .unwrap();
        assert_eq!(
            actual.branches().len(),
            expected.len(),
            "no hidden product branch"
        );
    }
}

pub(super) fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(CourtIssuer, subject).unwrap()
}

pub(super) fn settings(snapshot: &Reader<'_, '_>) -> [u64; 2] {
    KEYS.map(|name| setting(snapshot, name).value.expect("the setting exists"))
}

pub(super) fn setting(snapshot: &Reader<'_, '_>, name: &str) -> GlobalFieldRead<u64> {
    use global::{SetGlobalBinding, SettingRow};
    snapshot
        .field::<SetGlobalBinding, _>(
            ApplicationMutationFieldScope::new(SettingRow::COL.key, name.to_owned()),
            SettingRow::COL.value,
        )
        .expect("read a globally granted key")
}

pub(super) fn set(
    session: &Session<'_>,
    name: &str,
    value: u64,
) -> GlobalAction<SettingsSchema, global::SetGlobalBinding> {
    use global::{SetGlobal, SetGlobalBinding, Setting, SettingRow};
    session
        .global()
        .action::<SetGlobalBinding, _>(
            Setting::reference(),
            SetGlobal {
                key: name.to_owned(),
                value,
            },
            ApplicationMutationFieldScope::new(SettingRow::COL.key, name.to_owned()),
        )
        .unwrap()
        .set(
            SettingRow::COL.value,
            ApplicationEncodedScalarValue::try_new(value).unwrap(),
        )
        .build()
        .unwrap()
}

pub(super) fn branch_has_grant(session: &Session<'_>) -> bool {
    session
        .eligibility(&grant_question(ChangeSetting::reference(), KEYS[0]))
        .expect("the installed branch S8 policy is observable")
        .is_eligible()
}

pub(super) fn grant_on_branch(session: &Session<'_>) {
    session
        .run(EnableGrant {
            key: KEYS[0].to_owned(),
            enabled: true,
        })
        .expect("the holder can enable their own branch-local grant");
}

fn key<E>(name: &str) -> WorthQueryApplicationEntityKey<SettingsSchema, E> {
    WorthQueryApplicationEntityKey::new(name).unwrap()
}

fn seed_branch(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SettingsSchema>,
    schema: &WorthQueryInstalledApplicationSchema<SettingsSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = schema
        .principal_binding(BranchContext::principal_binding())
        .unwrap();
    for (subject, number) in SUBJECTS {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
            number,
            identity(subject),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
        let (scope, value) = match subject {
            OWNER => (KEYS[1], INITIAL[1]),
            BRANCH_ONLY => (KEYS[0], INITIAL[0]),
            _ => continue,
        };
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Setting::reference(), key(scope))
                .field(SettingRow::COL.key, scope.to_owned())
                .field(SettingRow::COL.value, value)
                .field(SettingRow::COL.enabled, subject == OWNER),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Grant::reference(),
            format!("grant-{subject}-{scope}"),
            key(subject),
            key(scope),
        ))?;
    }
    Ok(())
}

fn seed_global(
    seed: &mut GlobalInitialState<'_, SettingsSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    use global::{Actor, ActorRow, Grant, Mapping, MappingRow, MapsTo, Setting, SettingRow};
    for (name, value) in KEYS.into_iter().zip(INITIAL) {
        seed.bind_entity(
            WorthQueryApplicationEntitySeed::new(Setting::reference(), key(name))
                .field(SettingRow::COL.key, name.to_owned())
                .field(SettingRow::COL.value, value)
                .field(SettingRow::COL.enabled, true),
        )?;
    }
    for (subject, number) in SUBJECTS {
        seed.bind_entity(
            WorthQueryApplicationEntitySeed::new(Actor::reference(), key(subject))
                .field(ActorRow::COL.number, number),
        )?;
        seed.bind_entity(
            WorthQueryApplicationEntitySeed::new(Mapping::reference(), key(subject))
                .field(MappingRow::COL.identity, identity(subject))
                .field(
                    MappingRow::COL.status,
                    WorthQueryPrincipalMappingStatus::Enabled,
                ),
        )?;
        seed.bind_relation(WorthQueryApplicationRelationSeed::new(
            MapsTo::reference(),
            format!("maps-{subject}"),
            key(subject),
            key(subject),
        ))?;
    }
    for subject in [OWNER, READER] {
        for name in KEYS {
            seed.bind_relation(WorthQueryApplicationRelationSeed::new(
                Grant::reference(),
                format!("grant-{subject}-{name}"),
                key(subject),
                key(name),
            ))?;
        }
    }
    Ok(())
}
