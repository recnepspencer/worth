//! A journal is reversed at most once, judged over every commit that touches a
//! journal: an ordinary reversal, and a merge that brings one from a branch.
//!
//! Cost: for each touched journal, its reversal edge and the reversals of the
//! journal it reverses. A journal is reversed by at most one other where the
//! rule held before, so the work is bounded by what the commit touched.
use bank_domain::schema::{BankSchema, JournalEntry, JournalReversal};
use worth_query_host::facade::application_invariants::{
    CustomInvariantLeaseBudget, WorthQueryApplicationInvariantContext,
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantEntityBinding,
    WorthQueryApplicationInvariantError, WorthQueryApplicationInvariantReadView,
    WorthQueryApplicationInvariantRelationBinding, WorthQueryApplicationInvariantRule,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict, WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};

/// The stable code a merge or commit that reverses a journal twice is refused with.
pub const JOURNAL_REVERSED_TWICE: &str = "bank.journal.reversed-twice";

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Journal = WorthQueryApplicationInvariantEntity<BankSchema, JournalEntry>;

pub(super) fn resolve_rule(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, BankSchema>,
) -> Result<BankSingleReversalRule, String> {
    Ok(BankSingleReversalRule {
        journal: resolver
            .typed_entity(JournalEntry::reference())
            .ok_or("missing bank journal entity")?,
        reversal: resolver
            .typed_relation(JournalReversal::reference())
            .ok_or("missing bank journal-reversal relation")?,
    })
}

pub(super) struct BankSingleReversalRule {
    journal: WorthQueryApplicationInvariantEntityBinding<BankSchema, JournalEntry>,
    reversal: WorthQueryApplicationInvariantRelationBinding<
        BankSchema,
        JournalReversal,
        JournalEntry,
        JournalEntry,
    >,
}

impl WorthQueryApplicationInvariantRule<BankSchema> for BankSingleReversalRule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Vec<Journal>;

    const USES_LEASE_BUDGET: bool = true;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, BankSchema>,
    ) -> Result<Self::Scope, Error> {
        let budget = planner.lease_budget();
        let proposed = planner.proposed();
        let journals = proposed
            .touched_entities_of(&self.journal)
            .map_err(Error::from)?;
        // Every read the verdict makes is made here first, so it is in scope.
        for journal in &journals {
            self.reversals_of_what(&proposed, journal, budget)?;
        }
        Ok(journals)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, BankSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        let proposed = context.proposed();
        for journal in scope {
            if self.reversals_of_what(&proposed, journal, context.lease_budget())? > 1 {
                let refusal = WorthQueryDomainRefusal::new(
                    JOURNAL_REVERSED_TWICE,
                    "This journal is already reversed. A journal is reversed only once.",
                )
                .expect("the reversal refusal is admissible");
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

impl BankSingleReversalRule {
    /// How many journals reverse the one `journal` reverses; none where it
    /// reverses nothing.
    fn reversals_of_what(
        &self,
        proposed: &WorthQueryApplicationInvariantReadView<'_, BankSchema>,
        journal: &Journal,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Result<usize, Error> {
        let mut most = 0;
        for reversed in proposed
            .relations_from(&self.reversal, journal)
            .map_err(Error::from)?
        {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let reversals = proposed
                .relations_to(&self.reversal, reversed.to())
                .map_err(Error::from)?;
            most = most.max(reversals.len());
        }
        Ok(most)
    }
}
