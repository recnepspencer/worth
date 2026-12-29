//! What a rule's callback cannot talk its way out of: the first charge or
//! read the host refused is the decision's answer, whatever it returns.

use std::cell::RefCell;

use super::{CheckReads, GateReads, Violation};
use crate::Error;

/// The first failure met while one callback runs. Only this crate makes one,
/// so no callback can clear it or offer another.
#[derive(Default)]
pub(super) struct Fault(RefCell<Option<Error>>);

impl Fault {
    /// Passes `step` on, keeping its error if it is the first.
    pub(super) fn keep<T>(&self, step: Result<T, Error>) -> Result<T, Error> {
        step.inspect_err(|error| {
            self.0.borrow_mut().get_or_insert_with(|| error.clone());
        })
    }

    pub(super) fn into_kept(self) -> Option<Error> {
        self.0.into_inner()
    }

    /// The decision of rule `name`: what was kept, else the callback's own
    /// `answer`, a violation refusing as that rule.
    pub(super) fn conclude(
        self,
        name: &'static str,
        answer: Result<(), Violation>,
    ) -> Result<(), Error> {
        match self.into_kept() {
            Some(fault) => Err(fault),
            None => answer.map_err(|violation| Error::RuleViolated {
                rule: name,
                message: violation.described(),
            }),
        }
    }
}

/// One scope's decision while its callback runs, shared by every row view
/// the callback is handed.
pub(super) struct Attempt<'a> {
    reads: CheckReads<'a>,
    fault: Fault,
}

impl<'a> Attempt<'a> {
    pub(super) fn new(reads: CheckReads<'a>) -> Self {
        Self {
            reads,
            fault: Fault::default(),
        }
    }

    pub(super) fn charge(&self, units: u64) -> Result<(), Error> {
        self.fault.keep((self.reads.charge)(units))
    }

    /// Runs `read` over the lookups of a changed-row decision. A scope
    /// without any refuses it, which is the rule's mistake, not a fault.
    pub(super) fn look_up<T>(
        &self,
        read: impl FnOnce(&GateReads<'a>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let lookups = (self.reads.lookups.as_ref())
            .ok_or_else(|| Error::invalid("rule", "lookups require Scope::changed()"))?;
        self.fault.keep(read(lookups))
    }

    pub(super) fn into_fault(self) -> Fault {
        self.fault
    }
}
