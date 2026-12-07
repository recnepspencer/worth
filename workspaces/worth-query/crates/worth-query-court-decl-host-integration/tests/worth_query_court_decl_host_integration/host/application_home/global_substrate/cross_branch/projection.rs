//! Enabled grants per key across every branch, bounded by the global value.
use super::super::schema::{branched, global, SettingsSchema};

use std::sync::{Arc, Mutex};
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::cross_branch_projection::*;
use worth_query_decl::facade::WorthCrossBranchProjection;
use worth_query_host::facade::application_invariants::{
    CrossBranchCommitRule, CrossBranchInvariants, WorthQueryApplicationInvariantSchemaResolver,
    WorthQueryCrossBranchProjection,
};

/// One branched grant row.
pub struct GrantRow {
    key: String,
    enabled: bool,
}

impl CrossBranchProjectionRow for GrantRow {
    const ENTITY: &'static str = "Setting";

    fn decode(fields: &CrossBranchRowFields<'_>) -> Result<Self, CrossBranchFieldDenial> {
        Ok(Self {
            key: fields
                .get(branched::SettingRow::COL.key)?
                .unwrap_or_default(),
            enabled: fields
                .get(branched::SettingRow::COL.enabled)?
                .unwrap_or(false),
        })
    }
}

#[derive(WorthCrossBranchProjection)]
#[worth_query(schema = SettingsSchema, ability = global::ChangeSetting::reference())]
pub struct EnabledGrants;

impl WorthCrossBranchProjectionSpec for EnabledGrants {
    type Row = GrantRow;
    type Key = String;
    type Contribution = u64;
    type Output = u64;

    fn map_entity(_: EntityId, delta: &EntityProjectionDelta<GrantRow>) -> Option<(String, u64)> {
        delta
            .after()
            .filter(|row| row.enabled)
            .map(|row| (row.key.clone(), 1))
    }

    fn reduce_key(
        _: &String,
        grants: &BranchContributionSet<'_, u64>,
        _: &CrossBranchGlobal<'_>,
    ) -> u64 {
        grants.entries().map(|(_, &grant)| grant).sum()
    }
}

/// No key may hold more enabled grants than its global value allows.
pub struct GrantCapacity;

/// Set only in a crash-barrier child: the World's judgment of a commit, the
/// second after the commit boundary's, writes this file and never returns, so
/// the process dies before the head move's journal member is written.
pub static PARK_BEFORE_PUBLICATION: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
static JUDGMENTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn park_if_requested() {
    let Some(ready) = PARK_BEFORE_PUBLICATION.lock().unwrap().clone() else {
        return;
    };
    if JUDGMENTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
        std::fs::write(ready, b"judging").unwrap();
        loop {
            std::thread::park();
        }
    }
}

impl WorthQueryCrossBranchInvariant for GrantCapacity {
    type Projection = EnabledGrants;

    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<String, u64>],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        park_if_requested();
        for change in changes {
            let Some(enabled) = change.after else {
                continue;
            };
            let unavailable = |cause: CrossBranchFieldDenial| CrossBranchInvariantRefusal {
                code: "capacity_unknown",
                detail: format!("{}: {cause:?}", change.key),
            };
            let capacity = match global
                .find(global::SettingRow::COL.key, &change.key)
                .map_err(unavailable)?
            {
                Some(setting) => global
                    .get(setting, global::SettingRow::COL.value)
                    .map_err(unavailable)?
                    .unwrap_or(0),
                None => 0,
            };
            if enabled > capacity {
                return Err(CrossBranchInvariantRefusal {
                    code: "capacity_exceeded",
                    detail: format!("{} enables {enabled} of {capacity}", change.key),
                });
            }
        }
        Ok(())
    }
}

/// The commit boundary at which the projection judges a commit.
pub struct GrantCommits;

impl ApplicationInvariantMarkerIdentity<SettingsSchema> for GrantCommits {
    const IDENTIFIER: &'static str = "global-settings-enabled-grant-capacity";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn definition() -> ApplicationInvariantDefinition<SettingsSchema, GrantCommits> {
    let targets = || [ApplicationInvariantScopeTarget::Entity("Setting".into())];
    ApplicationInvariantDefinition::new(
        GrantCommits::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            targets(),
            targets(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}

pub type Projection = WorthQueryCrossBranchProjection<EnabledGrants>;

/// Keys whose last referencing branch released them, in publication order.
pub type Reclaimed = Arc<Mutex<Vec<String>>>;

/// One Home's projection, keyed by the global setting each key names.
pub fn declare() -> (Arc<Projection>, Reclaimed) {
    let reclaimed = Reclaimed::default();
    let log = reclaimed.clone();
    let projection = Projection::declare(
        CrossBranchInvariants::default()
            .with(GrantCapacity)
            .keyed_by(global::SettingRow::COL.key)
            .on_reclaim(move |key: &String| log.lock().unwrap().push(key.clone())),
    );
    (projection, reclaimed)
}

/// Binds the Home's commit rule to the projection its runtime carries.
pub fn bind(
    projection: Arc<Projection>,
) -> impl for<'resolver> FnOnce(
    &WorthQueryApplicationInvariantSchemaResolver<'resolver, SettingsSchema>,
)
    -> Result<CrossBranchCommitRule<SettingsSchema, EnabledGrants>, String>
       + Send
       + 'static {
    move |resolver| CrossBranchCommitRule::resolve(resolver, projection)
}
