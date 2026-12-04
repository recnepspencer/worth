//! What a principal's relationship-based reach admits: which touched records a
//! scoped diff or preview shows it, and whether it may land a merge without the
//! merge ability.
//!
//! Reach is the program's ReBAC policy asked of one record at a time, by its key,
//! on the serving branch. What a principal does not reach is withheld before
//! anything is drafted, so it changes neither what is reported nor how much.

use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationBindingContext, ApplicationReadableScalarValueBinding,
    ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{
        touched_subjects, WorthQueryAdmittedDisclosure, WorthQueryReachKey,
        WorthQueryTouchedSubject, WorthQueryTouchedSubjects, WorthQueryTouchingSides,
    },
    branch_merge::AspectValue,
    eligibility::{WorthQueryAbilityEligibilityDenial, WorthQueryEligibilityQuestion},
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequest;
use worth_runtime_world::facade::ProductBranchObservation;

use super::decision::BranchOperation;
use super::{BranchAbility, BranchDenial};
use crate::program::InstallableProgram;

type ReachAsk<Schema> = Box<
    dyn Fn(
            &AspectValue,
            &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
            &WorthQueryAdvancementPhase<'_>,
        ) -> Result<bool, BranchDenial>
        + Send
        + Sync,
>;

/// One reach a program declares: a kind of record, its key and the question
/// asked of each record of it.
pub(super) struct Reach<Schema> {
    key: WorthQueryReachKey,
    ask: ReachAsk<Schema>,
}

impl<Schema: ApplicationSchema> Reach<Schema> {
    /// Ask `question` of each record by its value of `key`. A stored key that does
    /// not decode, or a record the serving branch cannot resolve, is unreached.
    pub(super) fn asking<Key, Context, Ability, Field>(
        reach: WorthQueryReachKey,
        _key: Key,
        question: impl Fn(Key::Value) -> WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        Key: RecordSelection,
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        let ask: ReachAsk<Schema> = Box::new(move |stored, request, phase| {
            let Ok(value) = <Key::Binding as ApplicationReadableScalarValueBinding>::decode(stored)
            else {
                return Ok(false);
            };
            match request.observe_eligibility(phase, &question(value)) {
                Ok(verdict) => Ok(verdict.is_eligible()),
                // A record the serving branch does not hold is reached by nobody.
                Err(WorthQueryAbilityEligibilityDenial::Scope(_)) => Ok(false),
                Err(cause) => Err(BranchDenial::from(cause)),
            }
        });
        Self { key: reach, ask }
    }
}

/// What authorizes a principal to land one merge.
pub(super) enum MergeAuthority {
    /// The merge ability, over the whole product.
    Ability,
    /// Reach over every record the source touched, asked again where the move is
    /// decided.
    Reach(WorthQueryTouchedSubjects),
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// `disclosed`, showing of a covered kind only the records the two heads
    /// touched that the principal reaches. One that may read branches is shown the
    /// whole product, so nothing is withheld from it. A record whose question
    /// stops before a verdict is unreached: whether it would have stopped depends
    /// on the record, which is not the principal's to learn.
    pub(super) fn within_reach(
        &self,
        disclosed: WorthQueryAdmittedDisclosure,
        heads: (&ProductBranchObservation, &ProductBranchObservation),
    ) -> Result<WorthQueryAdmittedDisclosure, BranchDenial> {
        if self.reach_keys().is_empty() || self.granted(BranchAbility::ReadBranches)? {
            return Ok(disclosed);
        }
        let sides = WorthQueryTouchingSides::Both;
        let touched = self.touched(&disclosed, heads, sides)?;
        let verdicts = self.verdicts(&touched, self.graph.current_world());
        let reached: Vec<bool> = verdicts
            .into_iter()
            .map(|one| one.unwrap_or(false))
            .collect();
        Ok(disclosed.beyond_reach(&touched, &reached))
    }

    /// Refuse a principal that holds neither the merge ability nor any reach,
    /// before anything of the merge is read.
    pub(super) fn admit_merge_authority(&self) -> Result<(), BranchDenial> {
        self.admit_reading()?;
        match self.reach_keys().is_empty() {
            true => self.require(BranchAbility::Merge),
            false => Ok(()),
        }
    }

    /// What authorizes landing `source` on `target`: the merge ability, or reach
    /// over every record the source touched since the merge bases.
    pub(super) fn merge_authority(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<MergeAuthority, BranchDenial> {
        self.review_merge_authority(target, source, false)
    }

    /// A resolved review can change records from either side, so approval
    /// under reach must cover both sides of its pinned draft.
    pub(super) fn review_merge_authority(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        resolved: bool,
    ) -> Result<MergeAuthority, BranchDenial> {
        let whole = self.admit_reading()?;
        if self.reach_keys().is_empty() || self.granted(BranchAbility::Merge)? {
            self.require(BranchAbility::Merge)?;
            return Ok(MergeAuthority::Ability);
        }
        let sides = if resolved {
            WorthQueryTouchingSides::Both
        } else {
            WorthQueryTouchingSides::Source
        };
        let touched = self.touched(&whole, (target, source), sides)?;
        self.require_reach(&touched, self.graph.current_world())?;
        Ok(MergeAuthority::Reach(touched))
    }

    /// Refuse unless every touched record is reached on `authority`, and none is
    /// of a kind no reach covers.
    pub(super) fn require_reach(
        &self,
        touched: &WorthQueryTouchedSubjects,
        authority: WorthQueryProductBranch,
    ) -> Result<(), BranchDenial> {
        let verdicts = self.verdicts(touched, authority);
        let reached = verdicts.into_iter().collect::<Result<Vec<_>, _>>()?;
        match touched.within_reach(&reached) {
            true => Ok(()),
            false => Err(BranchDenial::RebacReachInsufficient),
        }
    }

    fn touched(
        &self,
        shown: &WorthQueryAdmittedDisclosure,
        heads: (&ProductBranchObservation, &ProductBranchObservation),
        sides: WorthQueryTouchingSides,
    ) -> Result<WorthQueryTouchedSubjects, BranchDenial> {
        let keys = self.reach_keys();
        touched_subjects(self.graph, self.execution, shown, &keys, heads, sides)
            .map_err(BranchDenial::Merge)
    }

    /// Whether the principal reaches each touched record under each key it is held
    /// by, asked on `authority`.
    fn verdicts(
        &self,
        touched: &WorthQueryTouchedSubjects,
        authority: WorthQueryProductBranch,
    ) -> Vec<Result<bool, BranchDenial>> {
        let reaches = self.authorization().reaches();
        let principal = self.session.call_principal();
        let request = self
            .session
            .request_as(&principal, self.scope())
            .on_branch(authority);
        let reach = |subject: &WorthQueryTouchedSubject| {
            (reaches[subject.reach()].ask)(subject.key(), &request, self.phase)
        };
        touched.subjects().iter().map(reach).collect()
    }

    /// Whether the principal reaches one record under every key it is asked
    /// by, on the serving branch. A record no reach asks about, or whose
    /// question stops before a verdict, is unreached.
    pub(super) fn reaches_record(&self, keys: &[(usize, AspectValue)]) -> bool {
        let reaches = self.authorization().reaches();
        let principal = self.session.call_principal();
        let request = self
            .session
            .request_as(&principal, self.scope())
            .on_branch(self.graph.current_world());
        let reached = |(at, key): &(usize, AspectValue)| {
            reaches
                .get(*at)
                .is_some_and(|reach| (reach.ask)(key, &request, self.phase).unwrap_or(false))
        };
        !keys.is_empty() && keys.iter().all(reached)
    }

    pub(super) fn reach_keys(&self) -> Vec<WorthQueryReachKey> {
        let reaches = self.authorization().reaches();
        reaches.iter().map(|reach| reach.key).collect()
    }
}
