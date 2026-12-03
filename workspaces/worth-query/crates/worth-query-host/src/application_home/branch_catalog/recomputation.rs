//! Deriving again what a settled merge, approval, promotion, pick or revert left
//! out of date.
//!
//! None of them carries derived output. The commit that settles one marks each
//! retained output whose reads it moved, so no demand takes it for current, and
//! the outputs a program declares here are then demanded on the target as the
//! session's principal, under its own authority. An ordinary query reads the
//! derived records as stored until then, as after any authored edit.

use worth_execution::report::Reportable as _;
use worth_query_declaration::facade::{
    application_program::{
        ApplicationConnectionShape, ApplicationFixedOutputRoot, ApplicationOutputGraphShape,
        WorthQueryApplicationRequiredOutputConnection,
    },
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{
        fragment::RecordSelection, ApplicationEntityMarkerIdentity,
        ApplicationReadableScalarValueBinding, ApplicationSchema,
        ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::{WorthQueryApplicationOutputDemand, WorthQueryProducerOutputFamily},
    application_home_integration::{
        affected_outputs, settled_outputs, WorthQueryRecomputedFamily, WorthQuerySettledOutput,
        WorthQuerySettlementCoupledFamily,
    },
    branch_merge::{
        AspectValue, WorthQueryBranchMergeDenial, WorthQueryDerivedOutput, WorthQueryImpactReads,
    },
    primary_graph::{WorthQueryApplicationProjection, WorthQueryPrimaryGraphApplicationRuntime},
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationOutputDemandProgress as Progress;

use super::decision::operate;
use super::impact_preview::ImpactReads as DeclaredImpactReads;
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::{InstallableProgram, Session};

/// Steps one demand may take. A demand that has not settled by then is left to
/// whoever demands the output next.
const DEMAND_STEPS: usize = 64;

type Family<S, Demand> = <Demand as WorthQueryApplicationOutputDemand<S>>::OutputFamily;
type Source<S, Demand> = <Family<S, Demand> as WorthQueryProducerOutputFamily<S>>::Source;
type SourceQuery<S, Demand> = <Source<S, Demand> as ApplicationQueryBinding<S>>::Query;
type SourceValue<S, Demand> = <<Source<S, Demand> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type RootConnection<S, Root> =
    <<Root as ApplicationOutputGraphShape<S>>::RootConnection as ApplicationConnectionShape<S>>::Binding;

/// Demands the output of the record one key names, and answers how many
/// producers that contacted, or why it did not settle.
type DeriveAgain<P> =
    Box<dyn Fn(&Session<'_, P>, &AspectValue) -> Result<usize, &'static str> + Send + Sync>;

struct RecomputedFamily<P: InstallableProgram> {
    name: &'static str,
    reads: DeclaredImpactReads<P::Schema>,
    family: WorthQueryRecomputedFamily,
    coupled: WorthQuerySettlementCoupledFamily,
    derive: DeriveAgain<P>,
}

/// The outputs a program derives again once a merge, approval, promotion, pick or
/// revert settles. An output it does not declare is marked out of date by the
/// settling commit, as by any other, and derived when it is next demanded.
pub struct MergeRecomputation<P: InstallableProgram> {
    families: Vec<RecomputedFamily<P>>,
}

impl<P: InstallableProgram> Default for MergeRecomputation<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: InstallableProgram> MergeRecomputation<P> {
    pub const fn new() -> Self {
        Self {
            families: Vec::new(),
        }
    }

    /// Derive the output `demand` asks for, of each record `key` names. `key` is
    /// the unique column the demand's source query is scoped by. Declare a family
    /// after those its producers consume.
    pub fn output<Root, Demand, Key>(
        mut self,
        key: Key,
        demand: fn(Key::Value) -> Demand,
    ) -> Self
    where
        Key: RecordSelection,
        Root: ApplicationOutputGraphShape<P::Schema> + ApplicationFixedOutputRoot,
        RootConnection<P::Schema, Root>:
            WorthQueryApplicationRequiredOutputConnection<P::Schema, Demand = Demand>,
        Demand: WorthQueryApplicationOutputDemand<P::Schema> + Send,
        SourceValue<P::Schema, Demand>: WorthQueryApplicationProjection<P::Schema, SourceQuery<P::Schema, Demand>>
            + Clone
            + 'static,
        SourceQuery<P::Schema, Demand>: 'static,
        <Source<P::Schema, Demand> as ApplicationQueryBinding<P::Schema>>::Input:
            ApplicationQueryIntent<P::Schema, Binding = Source<P::Schema, Demand>>,
        <Source<P::Schema, Demand> as ApplicationQueryBinding<P::Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                P::Schema,
                <Source<P::Schema, Demand> as ApplicationQueryBinding<P::Schema>>::PrincipalIdentity,
            >,
{
        let name =
            <Family<P::Schema, Demand> as WorthQueryProducerOutputFamily<P::Schema>>::IDENTITY;
        let coupled =
            WorthQuerySettlementCoupledFamily::of::<P::Schema, Root, Demand, Key>(key, demand);
        self.families.push(RecomputedFamily {
            name,
            reads: source_reads::<P::Schema, Demand>,
            family: WorthQueryRecomputedFamily::of(name, key),
            coupled,
            derive: Box::new(move |session, stored| {
                let key = <Key::Binding as ApplicationReadableScalarValueBinding>::decode(stored)
                    .map_err(|_| "query.host.merge_recomputation.key_undecodable")?;
                let (principal, scope) = (session.call_principal(), session.fresh_scope());
                let mut asked = session
                    .request_as(&principal, &scope)
                    .demand(demand(key))
                    .start_in_program::<P, Root>(session.home.runtime())
                    .map_err(|cause| cause.report_code().as_str())?
                    .into_continuation();
                let settled = (0..DEMAND_STEPS).find_map(|_| {
                    match session.compute().advance_demand(&mut asked) {
                        Ok(Progress::Settled(settled)) => {
                            Some(Ok(settled.producer_contacts_in_this_demand()))
                        }
                        Ok(Progress::Progressed | Progress::Pending) => None,
                        Err(cause) => Some(Err(cause.report_code().as_str())),
                    }
                });
                asked.close();
                settled.unwrap_or(Err("query.host.merge_recomputation.demand_pending"))
            }),
        });
        self
    }
}

impl<P: InstallableProgram> MergeRecomputation<P> {
    /// What each declared family's source query reads, in declared order.
    pub(super) fn impact_reads(&self) -> Vec<DeclaredImpactReads<P::Schema>> {
        self.families.iter().map(|family| family.reads).collect()
    }

    /// The declared families that can couple directly into a settlement commit.
    pub(super) fn coupled_families(&self) -> Vec<WorthQuerySettlementCoupledFamily> {
        self.families
            .iter()
            .map(|family| family.coupled.clone())
            .collect()
    }
}

/// The reads of a family's source query, as the source of its output entity.
fn source_reads<S, Demand>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
) -> Result<WorthQueryImpactReads, WorthQueryBranchMergeDenial>
where
    S: ApplicationSchema,
    Demand: WorthQueryApplicationOutputDemand<S>,
    SourceValue<S, Demand>: WorthQueryApplicationProjection<S, SourceQuery<S, Demand>>,
{
    type Entity<S, D> = <Family<S, D> as WorthQueryProducerOutputFamily<S>>::Entity;
    let reads = WorthQueryImpactReads::query::<S, Source<S, Demand>>(application)?;
    Ok(reads.producing(
        <Family<S, Demand> as WorthQueryProducerOutputFamily<S>>::IDENTITY,
        <Entity<S, Demand> as ApplicationEntityMarkerIdentity<S>>::IDENTIFIER,
    ))
}

/// A recomputed output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecomputedOutput {
    family: &'static str,
    key: AspectValue,
}

impl RecomputedOutput {
    /// Its family's declared identity.
    pub const fn family(&self) -> &'static str {
        self.family
    }

    /// The key of the record it is of.
    pub const fn key(&self) -> &AspectValue {
        &self.key
    }
}

/// An output a settlement left out of date.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnsettledOutput {
    output: RecomputedOutput,
    code: &'static str,
}

impl UnsettledOutput {
    pub const fn output(&self) -> &RecomputedOutput {
        &self.output
    }

    /// The code of what its demand was refused with.
    pub const fn code(&self) -> &'static str {
        self.code
    }
}

/// What a settlement leaves its target to derive again, besides each retained
/// output whose reads it moved.
pub(super) enum Owed {
    /// The outputs the draft that settled set aside.
    Drafted(Vec<WorthQueryDerivedOutput>),
    /// The outputs the branch's latest settlement set aside, drafted again from
    /// its history: what an interrupted or repeated settlement still owes.
    Settled,
}

/// What a settlement derived again on its target. The target moved once more for
/// each output recomputed, so its revision is past the one that settled.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RecomputedOutputs {
    recomputed: Vec<RecomputedOutput>,
    unsettled: Vec<UnsettledOutput>,
    undecided: Option<&'static str>,
    /// The branch's revision once the outputs were derived.
    settled: Option<ProductRevision>,
}

impl RecomputedOutputs {
    /// Each output a producer ran for, in the order they ran. One whose reads the
    /// settlement left as they were is not among them.
    pub fn recomputed(&self) -> &[RecomputedOutput] {
        &self.recomputed
    }

    /// Each output still out of date. A demand does not take it for current, as
    /// after any edit, and derives it; an ordinary query reads it as stored.
    pub fn unsettled(&self) -> &[UnsettledOutput] {
        &self.unsettled
    }

    /// Why which outputs to derive again was not learned, where it was not.
    pub const fn undecided(&self) -> Option<&'static str> {
        self.undecided
    }

    /// The revision the target reached once its outputs were derived again:
    /// the one its next move expects. Absent where the program derives
    /// nothing again, or which outputs to derive was not learned.
    pub const fn settled_revision(&self) -> Option<ProductRevision> {
        self.settled
    }

    /// Whether every declared output is current.
    pub const fn is_complete(&self) -> bool {
        self.unsettled.is_empty() && self.undecided.is_none()
    }

    /// Outputs already recomputed atomically inside the settlement commit.
    pub(super) fn from_settled(
        revision: ProductRevision,
        settled: &[WorthQuerySettledOutput],
    ) -> Self {
        Self {
            recomputed: settled
                .iter()
                .map(|one| RecomputedOutput {
                    family: one.family,
                    key: one.key.clone(),
                })
                .collect(),
            unsettled: Vec::new(),
            undecided: None,
            settled: (!settled.is_empty()).then_some(revision),
        }
    }
}

/// Filter out derived outputs already recomputed inside the atomic settlement commit.
pub(super) fn remaining_derived(
    derived: &[WorthQueryDerivedOutput],
    settled: &[WorthQuerySettledOutput],
) -> Vec<WorthQueryDerivedOutput> {
    if settled.is_empty() {
        return derived.to_vec();
    }
    derived
        .iter()
        .filter(|item| {
            !settled
                .iter()
                .any(|done| done.family == item.family() && done.source == item.source())
        })
        .cloned()
        .collect()
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Derive again each declared output of `branch` that its latest merge,
    /// approval, promotion, pick or revert left to derive, and each it retains
    /// whose reads moved. Those settlements do this of themselves; this finishes
    /// one a crash interrupted after it settled. What the settlement set aside
    /// is read again from the branch's history, so nothing of it need have
    /// survived the crash; an output already current is not derived twice.
    ///
    /// It needs the ability to read branches, and refuses a fork's branch
    /// (`ForkConfined`): which outputs are owed names records of the whole
    /// product. It answers rather than refuses: where that question is denied,
    /// or the settlement cannot be read again, nothing is derived and
    /// [`RecomputedOutputs::undecided`] carries the refusal's code.
    pub fn recompute_outputs(&self, branch: WorthQueryProductBranch) -> RecomputedOutputs {
        self.derive_again(branch, Owed::Settled)
    }

    /// Derive again what `owed` names and each retained output whose reads
    /// moved. It runs once the settlement has released the branch-movement
    /// turn: publishing a derived output wakes its consumers, and one may move
    /// a branch itself.
    pub(super) fn derive_again(
        &self,
        branch: WorthQueryProductBranch,
        owed: Owed,
    ) -> RecomputedOutputs {
        self.derive_remaining(branch, owed, RecomputedOutputs::default())
    }

    /// Finish any uncoupled outputs still owed after an atomic settlement.
    /// When every affected output already settled inside the composite commit,
    /// no follow-up demand runs and the branch head does not move again.
    pub(super) fn derive_remaining(
        &self,
        branch: WorthQueryProductBranch,
        owed: Owed,
        mut outputs: RecomputedOutputs,
    ) -> RecomputedOutputs {
        let declared = P::merge_recomputation().families;
        if declared.is_empty() {
            return outputs;
        }
        let families: Vec<_> = declared.iter().map(|declared| declared.family).collect();
        let affected = operate(self.session, |operation| {
            // Which outputs are owed names records of the whole product.
            operation.require(BranchAbility::ReadBranches)?;
            operation.refuse_fork_branch(branch)?;
            let (graph, execution) = (operation.graph, operation.execution);
            let derived = match owed {
                Owed::Drafted(derived) => derived,
                Owed::Settled => {
                    settled_outputs(graph, operation.phase, &P::merge_policies(), branch)
                        .map_err(BranchDenial::Merge)?
                }
            };
            let target = operation.observe(branch)?;
            affected_outputs(graph, execution, &target, &families, &derived)
                .map_err(BranchDenial::Merge)
        });
        let affected = match affected {
            Ok(affected) => affected,
            Err(cause) => {
                outputs.undecided = Some(cause.report_code().as_str());
                return outputs;
            }
        };
        if affected.is_empty() {
            if outputs.settled.is_none() {
                outputs.settled = self.observe(branch).map(|head| head.revision()).ok();
            }
            return outputs;
        }
        let session = self.session.for_branch(branch);
        for one in affected {
            let declared = &declared[one.family()];
            let output = RecomputedOutput {
                family: declared.name,
                key: one.key().clone(),
            };
            match (declared.derive)(&session, one.key()) {
                // What it read is as it was: the retained output stands.
                Ok(0) => {}
                Ok(_) => outputs.recomputed.push(output),
                Err(code) => outputs.unsettled.push(UnsettledOutput { output, code }),
            }
        }
        outputs.settled = self.observe(branch).map(|head| head.revision()).ok();
        outputs
    }
}
