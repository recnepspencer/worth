//! Evaluating the policy's path rules for one row: each rule's hops walked
//! from the row's entity, within the policy's traversal budget.

use std::collections::BTreeSet;

use worth_id::EntityId;

use super::path::{HopDirection, PathEffect, PathRule};
use super::tally::Tally;
use super::Access;
use crate::facts::{GrantEffect, PurposeId};
use crate::Error;

impl Access<'_> {
    /// What the policy's path rules for the audience's purpose allow and
    /// deny on `entity`. A walk expanding more entities than the policy's
    /// traversal budget fails closed.
    pub(super) fn path_tally(&self, entity: EntityId) -> Result<Tally, Error> {
        let policy = self.authorizer.policy();
        let purpose = self.audience.purpose();
        let mut tally = Tally::default();
        for rule in policy.path_rules() {
            // A purpose only narrows what an allow opens: the caller
            // declares it, so a deny binds whatever purpose is declared.
            let applies = match rule.effect() {
                PathEffect::Allow(_) => PurposeId::admits(rule.purpose(), purpose),
                PathEffect::Deny(_) => true,
            };
            if !applies || !self.path_reaches(rule, entity)? {
                continue;
            }
            let (effect, rights) = match rule.effect() {
                PathEffect::Allow(rights) => (GrantEffect::Allow, rights),
                PathEffect::Deny(rights) => (GrantEffect::Deny, rights),
            };
            let held = policy.table().mask(&rights);
            tally = tally.with_rights(effect, self.opened(effect, rule.purpose(), held));
        }
        Ok(tally)
    }

    /// Whether `rule`'s hops lead from `entity` to one of the subjects.
    fn path_reaches(&self, rule: &PathRule, entity: EntityId) -> Result<bool, Error> {
        let budget = self.authorizer.policy().traversal_budget();
        let facts = self.authorizer.facts();
        let mut frontier = BTreeSet::from([entity]);
        let mut expanded = 0usize;
        let mut stepped = Vec::new();
        let last = rule.hops().len().saturating_sub(1);
        for (step, hop) in rule.hops().iter().enumerate() {
            let mut reached = BTreeSet::new();
            for &node in &frontier {
                expanded += 1;
                if expanded > budget {
                    return Err(Error::TraversalBudgetExceeded { budget });
                }
                stepped.clear();
                match hop.direction() {
                    HopDirection::Out => facts.related(node, hop.relation(), &mut stepped),
                    HopDirection::In => facts.relating(node, hop.relation(), &mut stepped),
                }
                reached.extend(stepped.iter().copied().filter(|&next| {
                    hop.predicate().is_none_or(|predicate| {
                        predicate.admits(facts.field(next, predicate.field()).as_ref())
                    })
                }));
            }
            // The last hop's ends are never expanded, so they are charged
            // here: a final hop fanning in from more entities than the
            // budget allows fails closed too.
            if step == last {
                expanded += reached.len();
                if expanded > budget {
                    return Err(Error::TraversalBudgetExceeded { budget });
                }
            }
            if reached.is_empty() {
                return Ok(false);
            }
            frontier = reached;
        }
        Ok(!rule.hops().is_empty() && frontier.iter().any(|end| self.subjects.contains(end)))
    }
}
