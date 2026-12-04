//! Observe real committed and proposed Source folds at the invariant boundary.
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_decl::facade::application_query::{
    ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource,
};
use worth_query_host::facade::application_entry::*;
use worth_query_host::facade::application_invariants::*;
use worth_query_host::facade::primary_graph::{
    WorthQueryManagedIndexInvariantDenial as FoldDenial, WorthQueryManagedIndexStop,
    WorthQueryManagedIndexWorkDenial,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

use focus_interval::FocusEnvelope;
use ranked_titles::{FindRankedTitles, RankedTitles};
use worth_query_host::facade::ordered_index::{
    WorthQueryManagedIndexFold, WorthQueryOrderedSlotBounds,
};

impl WorthQueryManagedIndexFold<DaymarkSchema> for FocusIntervalIndex {
    type Summary = FocusEnvelope;
}
/// Its provider declares no fold identity, so it prunes but never folds.
impl WorthQueryManagedIndexFold<DaymarkSchema> for TitlePrefixIndex {
    type Summary = WorthQueryOrderedSlotBounds;
}

type FoldPair = (FocusEnvelope, FocusEnvelope);
pub(super) type FoldRecords = Mutex<Option<Vec<FoldPair>>>;

pub struct CheckFold;
impl ApplicationInvariantMarkerIdentity<DaymarkSchema> for CheckFold {
    const IDENTIFIER: &'static str = "ObserveOrderedIndexFolds";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub(super) type Rules = ApplicationRuleList<
    ApplicationRuleAt<
        ApplicationSharedRuleRef<DaymarkSchema, CheckFold>,
        ApplicationCommitBoundary,
    >,
    ApplicationRuleLeaf,
>;

pub(super) fn definition() -> ApplicationInvariantDefinition<DaymarkSchema, CheckFold> {
    let closure = [
        ApplicationInvariantScopeTarget::Entity("Workspace".into()),
        ApplicationInvariantScopeTarget::Entity("TaskItem".into()),
        ApplicationInvariantScopeTarget::Relation("ContainsTask".into()),
    ];
    ApplicationInvariantDefinition::new(
        CheckFold::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            closure.clone(),
            closure,
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
    .managed_index_source(FocusIntervalIndex::reference())
    .managed_index_source(TitlePrefixIndex::reference())
    .managed_index_source(RankedTitles::reference())
    .managed_index_cold_sources(ApplicationManagedIndexColdSource::AdmitRebuild)
}

pub(super) fn install_rule(
    setup: &mut WorthQueryApplicationContributionSetup<'_, DaymarkSchema>,
    records: Option<Arc<FoldRecords>>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.invariant(
        CheckFold::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        move |resolver| {
            Ok(Rule {
                focus: resolver
                    .typed_managed_index(FocusIntervalIndex::reference())
                    .ok_or("missing Focus Source")?,
                title: resolver
                    .typed_managed_index(TitlePrefixIndex::reference())
                    .ok_or("missing Title Source")?,
                ranked: resolver
                    .typed_managed_index(RankedTitles::reference())
                    .ok_or("missing Ranked Source")?,
                records,
            })
        },
    )
}

struct Rule {
    focus: WorthQueryApplicationInvariantManagedIndexBinding<DaymarkSchema, FocusIntervalIndex>,
    title: WorthQueryApplicationInvariantManagedIndexBinding<DaymarkSchema, TitlePrefixIndex>,
    ranked: WorthQueryApplicationInvariantManagedIndexBinding<DaymarkSchema, RankedTitles>,
    records: Option<Arc<FoldRecords>>,
}

impl WorthQueryApplicationInvariantRule<DaymarkSchema> for Rule {
    type Scope = Option<(
        WorthQueryPreparedInvariantManagedIndex<DaymarkSchema, FocusIntervalIndex>,
        WorthQueryPreparedInvariantManagedIndex<DaymarkSchema, TitlePrefixIndex>,
        WorthQueryPreparedInvariantManagedIndex<DaymarkSchema, RankedTitles>,
        Arc<FoldRecords>,
    )>;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;
    const USES_LEASE_BUDGET: bool = true;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, DaymarkSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError> {
        let Some(records) = self
            .records
            .as_ref()
            .filter(|records| records.lock().unwrap().is_some())
        else {
            return Ok(None);
        };
        if !planner.lease_budget().checkpoint(1) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        Ok(Some((
            planner.retain_managed_index(&self.focus)?,
            planner.retain_managed_index(&self.title)?,
            planner.retain_managed_index(&self.ranked)?,
            Arc::clone(records),
        )))
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, DaymarkSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let Some((focus, title, ranked, records)) = scope else {
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        };
        let focus = context.managed_index(focus)?;
        let proposed = focus.proposed().root_summary()?.into_summary();
        let committed = focus.committed().root_summary()?.into_summary();
        assert_unavailable(
            context
                .managed_index(title)?
                .proposed()
                .root_summary()
                .unwrap_err(),
        );
        let ranked = context.managed_index(ranked)?;
        let probe = "posting:Alpha".to_owned();
        for read in [ranked.committed(), ranked.proposed()] {
            let denial = read.query(&probe).unwrap_err();
            assert!(
                matches!(
                    denial,
                    FoldDenial::Provider(WorthQueryManagedIndexWorkDenial::Controlled(
                        WorthQueryManagedIndexStop::IncompleteCoverage
                    ))
                ),
                "{denial:?}",
            );
        }
        if !context
            .lease_budget()
            .claim_result(size_of::<FoldPair>() as u64)
        {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        records
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .push((committed, proposed));
        Ok(if proposed.max_end == 999 {
            WorthQueryApplicationInvariantVerdict::Violation(())
        } else {
            WorthQueryApplicationInvariantVerdict::Pass
        })
    }
}

fn assert_unavailable(denial: FoldDenial) {
    assert!(
        matches!(
            denial,
            FoldDenial::Provider(WorthQueryManagedIndexWorkDenial::Controlled(
                WorthQueryManagedIndexStop::SummaryUnavailable
            ))
        ),
        "{denial:?}"
    );
}

fn brute_force(rows: &[(i64, i64)]) -> FocusEnvelope {
    FocusEnvelope {
        min_start: rows.iter().map(|row| row.0).min().unwrap_or(i64::MAX),
        max_end: rows.iter().map(|row| row.1).max().unwrap_or(i64::MIN),
    }
}

#[test]
fn invariant_reads_admit_committed_and_proposed_checkpointable_roots() {
    let records = Arc::new(FoldRecords::default());
    let host = install_configured(
        &[],
        limits(None, None),
        Configuration {
            fold_records: Some(records.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let focus = || {
        request.query(FindFocusOverlap {
            workspace: "main".into(),
            window: FocusWindow {
                start: -100,
                end: 100,
            },
        })
    };
    let title = || {
        request.query(FindTitlePrefix {
            workspace: "main".into(),
            prefix: "a".into(),
        })
    };
    let focus_index = focus().open_index::<FocusIntervalIndex>().unwrap();
    let title_index = title().open_index::<TitlePrefixIndex>().unwrap();
    focus().rebuild_index(&focus_index).unwrap();
    title().rebuild_index(&title_index).unwrap();
    let ranked = || {
        request.query(FindRankedTitles {
            workspace: "main".into(),
            term: "posting:Alpha".into(),
        })
    };
    let ranked_index = ranked().open_index::<RankedTitles>().unwrap();
    ranked().rebuild_index(&ranked_index).unwrap();
    *records.lock().unwrap() = Some(Vec::new());

    let first = [(20, 40)];
    let both = [(20, 40), (-10, 70)];
    let refused = [(20, 40), (-10, 70), (-100, 999)];
    let expect_last_fold = |before: &[(i64, i64)], after: &[(i64, i64)]| {
        assert_eq!(
            records.lock().unwrap().as_mut().unwrap().pop(),
            Some((brute_force(before), brute_force(after)))
        );
    };
    create_task(&host, 1, "Alpha", 20, 40, 1);
    expect_last_fold(&[], &first);
    create_task(&host, 2, "Beta", -10, 70, 2);
    expect_last_fold(&first, &both);
    let denied = try_create_task(&host, 3, "Refused", -100, 999, 3);
    assert!(!matches!(
        denied,
        Ok(WorthQueryApplicationMutationOutcome::Committed { .. })
    ));
    expect_last_fold(&both, &refused);
    delete_task(&host, 2, 4);
    expect_last_fold(&both, &first);
    delete_task(&host, 1, 5);
    expect_last_fold(&first, &[]);
}
