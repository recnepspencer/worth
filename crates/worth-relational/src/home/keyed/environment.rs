//! Each principal's creation key is decided under the fork's writer fence.
//! A retry never allocates a branch or tests the source's newer head.

use worth_authz::{Ability, BranchProtection};
use worth_id::{BranchId, Derivation, Domain, Stamp};
use worth_value::Timestamp;

use super::{admission, run_key, watermark_key, KeyScope, KeyedOutcome};
use crate::commit::DbRoot;
use crate::home::{BranchBinding, CommitOutcome, ForkPlan, Home, RecordEdit};
use crate::kernel::KeyAdmission;
use crate::lifecycle::{admit, ForkOp, GatePass};
use crate::rows::{BranchSharingRow, KeyedReceiptRow, KeyedResult, LoggedWrite};
use crate::view::require_branch_right;
use crate::{Error, ExpectedHeadToken, Reader};

/// Materialize the two copies of the same binding from the verified cut.
fn evidence(
    branch: BranchId,
    creator: Reader,
    expected: ExpectedHeadToken,
    bound: [u8; 32],
    (key, issued): ([u8; 32], Timestamp),
) -> (BranchBinding, LoggedWrite) {
    let binding = BranchBinding::Environment {
        branch,
        digest: bound,
        creator,
        source: expected.branch,
        head: expected.head,
        generation: expected.movement_generation,
    };
    let receipt = KeyedReceiptRow {
        principal: creator.principal(),
        bound,
        issued,
        result: KeyedResult::Environment(branch),
    };
    let write = LoggedWrite::authored(
        run_key(KeyScope::Creation(creator.principal()), key),
        Some(receipt.cell()),
    );
    (binding, write)
}

fn digest(
    from: BranchId,
    reader: Reader,
    name: &str,
    protection: BranchProtection,
    expected: ExpectedHeadToken,
) -> [u8; 32] {
    let hash = Derivation::new(Domain::KeyedReceipt)
        .framed(b"environment")
        .u64(from.get())
        .fixed(&expected.home.to_bytes())
        .u64(expected.branch.get())
        .fixed(&expected.head.to_bytes())
        .u64(expected.movement_generation)
        .framed(name.as_bytes())
        .u64(BranchSharingRow::of(protection).bits())
        .fixed(&reader.principal().to_le_bytes());
    match reader.purpose() {
        Some(purpose) => hash.fixed(&purpose.get().to_le_bytes()).finish(),
        None => hash.finish(),
    }
}

/// A source or target the creator cannot use reads as one never created.
fn hidden(error: Error) -> Error {
    if matches!(
        error,
        Error::UnknownBranch(_) | Error::Authz(worth_authz::Error::MissingRight { .. })
    ) {
        Error::CreationNoLongerVisible
    } else {
        error
    }
}

#[derive(Clone, Copy)]
enum Creation {
    Create(BranchId),
    Replay(BranchId, Stamp),
    Conflict,
}

impl Creation {
    fn finish(
        answer: Option<Self>,
        outcome: CommitOutcome,
        issued: Timestamp,
    ) -> Result<KeyedOutcome<BranchId>, Error> {
        match outcome {
            CommitOutcome::Committed(receipt) => {
                Ok(answer.ok_or(Error::Poisoned)?.outcome(receipt, issued))
            }
            CommitOutcome::ProvenNoEffect(error) => Err(error),
            CommitOutcome::Indeterminate(error) => Ok(KeyedOutcome::Indeterminate(error)),
        }
    }

    fn outcome(self, receipt: super::Receipt, issued: Timestamp) -> KeyedOutcome<BranchId> {
        match self {
            Self::Create(branch) => KeyedOutcome::Executed(branch, receipt),
            Self::Replay(_, stamp) => KeyedOutcome::Replayed {
                stamp,
                issued,
                effects: Vec::new(),
            },
            Self::Conflict => KeyedOutcome::Conflict,
        }
    }
}

impl Home {
    /// Resolve using one published root. Never disclose a replacement,
    /// another creator's receipt, or a branch the creator can no longer enter.
    pub fn created_environment(
        &self,
        from: BranchId,
        reader: Reader,
        key: ([u8; 32], Timestamp),
    ) -> Result<BranchId, Error> {
        let records = self.home_records()?;
        match self.creation(&records.root, from, reader, key, None)? {
            Creation::Replay(branch, _) => Ok(branch),
            Creation::Create(_) | Creation::Conflict => Err(Error::CreationNoLongerVisible),
        }
    }

    /// A durable environment and its receipt occupy a single fork delta.
    /// The note installs the host name and reverse label at that same cut.
    pub fn fork_environment_keyed<E: From<Error>>(
        &self,
        from: BranchId,
        reader: Reader,
        (name, protection): (&str, BranchProtection),
        key: ([u8; 32], Timestamp),
        expected: ExpectedHeadToken,
        note: impl FnOnce(&mut RecordEdit<'_>, BranchBinding) -> Result<(), E>,
    ) -> Result<KeyedOutcome<BranchId>, E> {
        let pass = admit::<ForkOp>(&self.shared.admission)?;
        let bound = digest(from, reader, name, protection, expected);
        let mut answer = None;
        let outcome = self.publish_home(&pass, self.lanes(&[from])?, |root| {
            let decision = self.creation(root, from, reader, key, Some((&pass, bound)))?;
            answer = Some(decision);
            let Creation::Create(branch) = decision else {
                return Ok::<_, E>(None);
            };
            if root.reference(from)?.token(root.home) != expected {
                return Err(Error::HeadMoved { branch: from }.into());
            }
            let (binding, write) = evidence(branch, reader, expected, bound, key);
            let plan = ForkPlan::environment(reader, protection);
            let delta = self.fork_delta(&pass, root, from, plan, Some(write), |edit, _, _| {
                note(edit, binding)?;
                edit.require_binding(name, binding)?;
                Ok::<_, E>(())
            })?;
            Ok(Some((delta, None)))
        })?;
        Ok(Creation::finish(answer, outcome, key.1)?)
    }

    fn creation(
        &self,
        root: &DbRoot,
        from: BranchId,
        reader: Reader,
        (key, issued): ([u8; 32], Timestamp),
        request: Option<(&GatePass<ForkOp>, [u8; 32])>,
    ) -> Result<Creation, Error> {
        let found = root
            .home_rows
            .get(&run_key(KeyScope::Creation(reader.principal()), key))?;
        let watermark = root.home_rows.get(&watermark_key())?;
        let fields = watermark.as_ref().map(|row| row.cell().as_ref());
        let decision = admission(found.is_some(), issued, fields);
        if decision == KeyAdmission::Unknown {
            return Err(Error::IdempotencyUnknown);
        }
        let now = self.now()?;
        let require = |branch, ability| {
            require_branch_right(
                root,
                &self.shared.schema,
                Some(reader.on(branch, now)),
                ability,
            )
            .map_err(hidden)
        };
        // The unkeyed fork names a forbidding source before any right, so a
        // first submission does too. A receipt's own refusals stay hidden.
        if let (KeyAdmission::Run, Some((pass, _))) = (decision, request) {
            pass.clear(from, root.protection(from).map_err(hidden)?)?;
        }
        require(from, Ability::Enter)?;
        require(from, Ability::Fork)?;
        if decision == KeyAdmission::Run {
            return Ok(Creation::Create(BranchId::new(root.next_branch)));
        }
        let row = found.ok_or(Error::Poisoned)?;
        let receipt = KeyedReceiptRow::decode(row.cell())?;
        let KeyedResult::Environment(branch) = receipt.result else {
            return Err(Error::Corrupt("environment receipt"));
        };
        if request.is_some_and(|(_, bound)| receipt.bound != bound || receipt.issued != issued) {
            return Ok(Creation::Conflict);
        }
        if reader.principal() != receipt.principal || receipt.issued != issued {
            return Err(Error::CreationNoLongerVisible);
        }
        require(branch, Ability::Enter)?;
        let records = RecordEdit::over(&root.home_rows);
        match records.binding(branch)? {
            Some((
                _,
                BranchBinding::Environment {
                    digest,
                    creator,
                    source,
                    ..
                },
            )) if creator == reader && source == from && digest == receipt.bound => {
                Ok(Creation::Replay(branch, row.stamp()))
            }
            _ => Err(Error::CreationNoLongerVisible),
        }
    }
}
