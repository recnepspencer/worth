//! Program transitions: a migration of one branch to the program's next
//! version, run only by a principal holding the schema's declared
//! transition capability, revalidated against every law and row rule of
//! the schema, and published as one compare-and-set commit or not at all.
//! The effect ledger is home rows the transition never touches, so an
//! effect enqueued by an action the new version retires still settles.

use worth_authz::{Audience, Authorizer, Decision, GrantTarget};
use worth_id::{BranchId, EntityId};

use super::receipt::Receipt;
use super::Home;
use crate::commit::Tx;
use crate::constraints::{check_all, check_class_grants};
use crate::git::CommitKind;
use crate::lifecycle::{admit, ProgramTransitionOp};
use crate::Error;

impl Home {
    /// Runs `migrate` on `branch` for `principal`, checks every law and
    /// rule of the schema over the whole branch, and publishes the result
    /// as one program-transition commit, refused if the head moved. The
    /// principal must hold the ability declared with
    /// [`SchemaBuilder::program_transitions`](crate::SchemaBuilder::program_transitions)
    /// on the branch; the facts deciding it are fenced like every other
    /// read, so a revocation racing the transition refuses it. Any refusal
    /// leaves the home exactly as it was.
    pub fn with_program_transition<R, E: From<Error>>(
        &self,
        principal: EntityId,
        branch: BranchId,
        migrate: impl FnOnce(&mut Tx) -> Result<R, E>,
    ) -> Result<(R, Receipt), E> {
        let pass = admit::<ProgramTransitionOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, branch, None)?;
        self.authorize_transition(&mut tx, principal)?;
        let expected = tx.reference.token(tx.base.home);
        let answer = migrate(&mut tx)?;
        check_all(&tx.schema.clone(), &mut tx.rows)?;
        check_class_grants(&tx.schema.clone(), &mut tx.home)?;
        tx.reconciles = true;
        let outcome = self.commit_at(&pass, tx, expected, CommitKind::ProgramTransition);
        Ok((answer, outcome.into_result()?))
    }

    fn authorize_transition(&self, tx: &mut Tx, principal: EntityId) -> Result<(), Error> {
        let branch = tx.branch;
        let ability = tx.schema.transition_ability().ok_or(Error::Schema(
            "the schema declares no program-transition capability",
        ))?;
        let policy = tx.schema.policy().clone();
        let audience = Audience::new(principal, branch, self.now()?);
        let decided = tx.with_facts(|facts| {
            Authorizer::new(facts, &policy)
                .access(audience)
                .map(|access| access.check_branch(ability, branch))
        })??;
        match decided {
            Decision::Allowed => {
                tx.observer = Some(audience);
                Ok(())
            }
            Decision::Denied(_) => Err(Error::Authz(worth_authz::Error::MissingRight {
                principal,
                ability,
                target: GrantTarget::Branch(branch),
            })),
        }
    }

    /// Unregisters schedule action `id`, as a program version that no
    /// longer has it does. Its effects already in the ledger still settle.
    pub fn retire_action(&self, id: u64) -> Result<bool, Error> {
        Ok(self
            .shared
            .actions
            .write()
            .map_err(|_| Error::Poisoned)?
            .remove(&id)
            .is_some())
    }
}
