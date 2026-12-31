//! The host-bound rule decisions a home is opened with: one closure per
//! rule its program declares host-bound, each bound once. Every door that
//! lowers the program refuses, before touching media, while one is missing,
//! bound twice, or bound to a rule the program does not declare so.

use std::collections::BTreeMap;

use worth_query_decl::lowering::RuleDecl;
use worth_query_decl::{lowering::RuleBinding, lowering::RuleCheck, ProgramDecl};

use crate::Error;

#[derive(Default)]
pub(crate) struct RuleRegistry {
    bound: BTreeMap<&'static str, RuleBinding>,
    twice: Option<&'static str>,
}

impl RuleRegistry {
    /// Keeps the first binding of a rule; a second refuses every open.
    pub(crate) fn bind(&mut self, binding: RuleBinding) {
        let name = binding.name();
        if self.bound.contains_key(name) {
            self.twice.get_or_insert(name);
            return;
        }
        self.bound.insert(name, binding);
    }

    /// Refuses a rule bound twice, or a binding naming no rule `program`
    /// declares. A declared rule's own binding is checked as it lowers.
    pub(crate) fn admit(&self, program: &ProgramDecl) -> Result<(), Error> {
        let refuse = |rule, reason| worth_query_decl::Error::RuleBinding { rule, reason };
        if let Some(rule) = self.twice {
            return Err(refuse(rule, "is bound twice on one home").into());
        }
        let rules = program.parts().rules;
        match (self.bound.keys()).find(|name| !rules.iter().any(|rule| rule.name() == **name)) {
            Some(name) => {
                Err(refuse(name, "is bound but the program declares no such rule").into())
            }
            None => Ok(()),
        }
    }

    /// `rule` as this home decides it.
    pub(crate) fn decide(&self, rule: RuleDecl) -> Result<RuleCheck, Error> {
        Ok(rule.decided_by(self.bound.get(rule.name()).cloned())?)
    }
}
