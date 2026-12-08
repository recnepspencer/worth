//! The producer's exclusive outcome follows the installed Home's history.
use super::measure::MeasureEvent;
use super::schema::{Footprint, FootprintRow, MeasureOutcome, ReadFootprint};
use super::settlement_publication_court::published_head_bytes;
use super::sizing::{Deepen, Widen, WidenAndMeasure};
use super::spatial_settlement_court::{incremental, index::ItemBoxes};
use super::*;
use worth_query_decl::facade::application_query::{ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource};
use std::sync::{Arc, Mutex};
use worth_query_decl::facade::{application_program::*, application_schema::*};
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome,
    application_invariants::*,
    branches::{
        BranchName, BranchRequestKey, CherryPickOptions, CherryPickParent, CommitId,
        ProposeOutcome, RefSpec,
    },
    forks::ForkSpec,
    primary_graph::WorthQueryApplicationUncommitted,
    product::WorthQueryProductBranch as Branch,
};

pub(super) fn outcome(area: u64) -> MeasureOutcome {
    match area {
        0..=9 => MeasureOutcome::Ready { area },
        10..=19 => MeasureOutcome::Failed { code: area },
        _ => MeasureOutcome::NeedsChoice { alternatives: area },
    }
}

pub(super) type CommitRules = ApplicationRuleList<
    ApplicationRuleAt<
        ApplicationLocalRuleRef<PartSchema, program::FootprintFeature, AreaLimit>,
        ApplicationCommitBoundary,
    >,
    ApplicationRuleLeaf,
>;

pub struct AreaLimit;
impl ApplicationInvariantMarkerIdentity<PartSchema> for AreaLimit {
    const IDENTIFIER: &'static str = "published-footprint-area-limit";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    let targets = || {
        let mut targets = vec![ApplicationInvariantScopeTarget::Entity("Footprint".into())];
        if incremental::active() {
            targets.extend([
                ApplicationInvariantScopeTarget::Entity("Part".into()),
                ApplicationInvariantScopeTarget::Relation("ItemMembership".into()),
            ]);
        }
        targets
    };
    let definition = ApplicationInvariantDefinition::new(
        AreaLimit::reference(),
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
    );
    if incremental::active() {
        schema.invariant(definition.managed_index_source(ItemBoxes::reference()).managed_index_cold_sources(ApplicationManagedIndexColdSource::AdmitRebuild))
    } else {
        schema.invariant(definition)
    }
}

impl AreaLimit {
    pub(super) fn resolve(
        resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, PartSchema>,
        enabled: bool,
    ) -> Result<AreaRule, String> {
        Ok(AreaRule {
            enabled,
            authored_delta: incremental::active()
                .then(|| incremental::AuthoredDelta::resolve(resolver))
                .transpose()?,
            footprint: resolver
                .typed_entity(Footprint::reference())
                .ok_or("footprint")?,
            area: resolver.typed_field(FootprintRow::COL.area).ok_or("area")?,
        })
    }
}

pub(super) struct AreaRule {
    enabled: bool,
    authored_delta: Option<incremental::AuthoredDelta>,
    footprint: WorthQueryApplicationInvariantEntityBinding<PartSchema, Footprint>,
    area: WorthQueryApplicationInvariantFieldBinding<PartSchema, Footprint, u64>,
}

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Touched = Vec<WorthQueryApplicationInvariantEntity<PartSchema, Footprint>>;
const AREA_LIMIT: &str = "footprint.area_limit";

impl WorthQueryApplicationInvariantRule<PartSchema> for AreaRule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Touched;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, PartSchema>,
    ) -> Result<Touched, Error> {
        if let Some(delta) = &self.authored_delta {
            delta.observe(planner)?;
        }
        if !self.enabled {
            return Ok(Vec::new());
        }
        let proposed = planner.proposed();
        let touched = proposed.touched_entities_of(&self.footprint)?;
        for row in &touched {
            proposed.field(&self.area, row)?;
        }
        Ok(touched)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, PartSchema>,
        touched: &Touched,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        for row in touched {
            if context
                .proposed()
                .field(&self.area, row)?
                .is_some_and(|area| area >= 100)
            {
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(
                    WorthQueryDomainRefusal::new(
                        AREA_LIMIT,
                        "The footprint area must be below 100.",
                    )
                    .unwrap(),
                ));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

const PART: u64 = 2;

fn assert_outcome(session: &Session<'_>, expected: MeasureOutcome) {
    let rows = session.query(ReadFootprint { part: PART }).unwrap();
    let [row] = rows.as_slice() else {
        panic!("one producer outcome is published: {rows:?}")
    };
    assert_eq!(row.outcome.as_ref(), Some(&expected));
}

fn branch(session: &Session<'_>, name: &str) -> Branch {
    let branches = session.branches();
    let main = session.branch();
    branches
        .create_branch(
            main,
            &BranchName::new(name).unwrap(),
            branches.observe(main).unwrap().revision(),
        )
        .unwrap()
        .branch()
}

fn commit(session: &Session<'_>) -> CommitId {
    let head = RefSpec::Head(session.branch());
    session.branches().merge_bases(&head, &head).unwrap()[0]
}

fn edit(session: &Session<'_>, width: u64) -> WorthQueryEditEnvelopeOutcome {
    session
        .batch()
        .ordered()
        .run(width, |draft| {
            draft.push_stage::<program::FootprintGraph, _>(WidenAndMeasure { part: PART, width });
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap()
        .unwrap()
}

fn assert_personal_history(session: &Session<'_>) {
    assert!(matches!(
        edit(session, 2),
        WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
    assert_outcome(session, MeasureOutcome::Ready { area: 6 });
    assert!(matches!(
        edit(session, 4),
        WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
    assert_outcome(session, MeasureOutcome::Failed { code: 12 });
    let undo = session.undo();
    let undone = undo.undo(undo.cursor().unwrap().head).unwrap();
    assert_outcome(session, MeasureOutcome::Ready { area: 6 });
    undo.redo(undone.current_head).unwrap();
    assert_outcome(session, MeasureOutcome::Failed { code: 12 });
}

fn assert_settlements(session: &Session<'_>, trace: &Mutex<Vec<MeasureEvent>>) {
    let main = session.branch();
    let branches = session.branches();
    let head = || branches.observe(main).unwrap().revision();
    let key = |text| BranchRequestKey::new(text).unwrap();
    let assert_settled = |expected| {
        assert_outcome(session, expected);
        assert_eq!(
            std::mem::take(&mut *trace.lock().unwrap()),
            [MeasureEvent::Fresh(PART)],
        );
    };

    let reviewed = branch(session, "reviewed");
    session
        .clone()
        .on_branch(reviewed)
        .run(Widen {
            part: PART,
            width: 6,
        })
        .unwrap();
    session
        .run(Deepen {
            part: PART,
            depth: 4,
        })
        .unwrap();
    super::atomic_merge_court::merge(session, reviewed);
    assert_settled(MeasureOutcome::NeedsChoice { alternatives: 24 });
    let merged = commit(session);

    branches
        .revert_commit(
            main,
            head(),
            &RefSpec::Commit(merged),
            CherryPickParent::Mainline(0),
        )
        .unwrap();
    assert_settled(MeasureOutcome::Failed { code: 16 });
    branches
        .reapply_undone_merge(main, head(), &commit(session))
        .unwrap();
    assert_settled(MeasureOutcome::NeedsChoice { alternatives: 24 });

    let approval = branch(session, "approval");
    session
        .clone()
        .on_branch(approval)
        .run(Widen {
            part: PART,
            width: 2,
        })
        .unwrap();
    let ProposeOutcome::Proposed(proposal) = branches
        .propose_merge(main, head(), approval, key("proposal"))
        .unwrap()
    else {
        panic!("the distinct authored change is reviewable")
    };
    let reviewed = branches.review_packet(proposal.id()).unwrap().digest();
    branches
        .approve_merge(main, &proposal, reviewed, head(), key("approval"))
        .unwrap();
    assert_settled(MeasureOutcome::Ready { area: 8 });

    let pick = branch(session, "pick");
    let on_side = session.clone().on_branch(pick);
    on_side
        .run(Widen {
            part: PART,
            width: 4,
        })
        .unwrap();
    let source = RefSpec::History(on_side.branches().disclose_head(pick).unwrap());
    on_side
        .branches()
        .cherry_pick(
            main,
            head(),
            &source,
            CherryPickParent::Single,
            CherryPickOptions::default(),
        )
        .unwrap();
    assert_settled(MeasureOutcome::Failed { code: 16 });

    let fork = branches
        .fork_environment(ForkSpec::sandbox("measure"))
        .unwrap();
    fork.session(session.principal(), &session.fresh_scope())
        .unwrap()
        .run(Widen {
            part: PART,
            width: 7,
        })
        .unwrap();
    let promotion = branches
        .allocate_promotion_key(&fork, main, head())
        .unwrap();
    branches
        .promote_from_fork(&fork, main, head(), promotion)
        .unwrap();
    assert_settled(MeasureOutcome::NeedsChoice { alternatives: 28 });
}

#[test]
fn a_published_outcome_follows_personal_history_and_branch_settlement() {
    for directory in [None, Some(temp_home("published-outcome"))] {
        let clock = WorthQueryAdmissionClock::system();
        let trace = Arc::new(Mutex::new(Vec::new()));
        let config = || program::MeasureConfig {
            publish_outcome: true,
            trace: Some(trace.clone()),
            ..Default::default()
        };
        let home = program::open_with_config(directory.as_deref(), &clock, config());
        let workshop = Workshop { home, clock };
        let session = workshop.session();
        assert_personal_history(&session);
        trace.lock().unwrap().clear();
        assert_settlements(&session, &trace);

        let before = session.undo().cursor().unwrap().head;
        let bytes = published_head_bytes(&workshop, &session);
        let refused = edit(&session, 25);
        let WorthQueryEditEnvelopeOutcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(
            denial,
        )) = refused
        else {
            panic!("the commit boundary must refuse the candidate: {refused:?}");
        };
        assert_eq!(
            denial
                .domain_refusal()
                .expect("typed area limit refusal")
                .code(),
            AREA_LIMIT,
        );
        assert_eq!(session.undo().cursor().unwrap().head, before);
        assert_eq!(published_head_bytes(&workshop, &session), bytes);
        assert_outcome(&session, MeasureOutcome::NeedsChoice { alternatives: 28 });
        drop(session);
        workshop.close();

        if let Some(path) = directory {
            let clock = WorthQueryAdmissionClock::system();
            let home = program::open_with_config(Some(&path), &clock, config());
            let reopened = Workshop { home, clock };
            let session = reopened.session();
            assert_eq!(published_head_bytes(&reopened, &session), bytes);
            assert_outcome(&session, MeasureOutcome::NeedsChoice { alternatives: 28 });
            drop(session);
            reopened.close();
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
