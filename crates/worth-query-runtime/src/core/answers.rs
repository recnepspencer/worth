//! The one check a supplied answer passes before it lands, whoever
//! supplies it. The home installs it, so neither a worker nor a session
//! can bring its own, and it sees only what the answerer was given.
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_query_decl::lowering::{FamilyAnswer, FamilyPart, PartKey, WorthAnswer};
use worth_query_decl::{lowering::RefusalOf, ProgramDecl, WorthBinaryValue};
use worth_store::{BlobId, BlobStore};
use worth_value::{decode_admitted, BlobRef, DecodeBudget};

use crate::error::AnswerRefusal;
use crate::Error;
use worth_exec::Work;

/// Why a check did not admit a value. Only [`Self::refused`] judges the
/// value: a stop or a failed read leaves the question open for a retry.
pub struct AnswerRejection<R>(Rejection<R>);

enum Rejection<R> {
    Refused(R),
    Stopped(Error),
}

impl<R> AnswerRejection<R> {
    /// The value is wrong, for the reason the answer declares.
    pub fn refused(reason: R) -> Self {
        Self(Rejection::Refused(reason))
    }
}

impl<R, E: Into<Error>> From<E> for AnswerRejection<R> {
    fn from(error: E) -> Self {
        Self(Rejection::Stopped(error.into()))
    }
}

/// One uploaded part bound to its coordinate in the supplying attempt.
#[derive(Clone, Copy, Debug)]
// v2-guard: plain-data
pub struct BoundPart {
    pub key: u64,
    pub blob: BlobRef,
}

/// The uploads of one attempt, still in custody, lent to a check. A value
/// supplied without uploads lends none.
pub struct UploadedParts<'a, A> {
    parts: &'a [BoundPart],
    blobs: &'a BlobStore,
    answer: PhantomData<fn() -> A>,
}

impl<A> UploadedParts<'_, A> {
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

impl<A: FamilyAnswer> UploadedParts<'_, A> {
    /// Every uploaded coordinate, ascending, with its payload's bytes.
    pub fn entries(&self) -> impl Iterator<Item = (<A::Part as FamilyPart>::Key, u64)> + '_ {
        self.parts.iter().filter_map(|part| {
            let key = <A::Part as FamilyPart>::Key::from_coordinate(part.key)?;
            Some((key, part.blob.length()))
        })
    }

    /// The payload uploaded at `key`, charged to `work` before it is read;
    /// `None` when no part has that coordinate.
    pub fn open(
        &self,
        key: <A::Part as FamilyPart>::Key,
        work: &Work,
    ) -> Result<Option<<A::Part as FamilyPart>::Payload>, Error> {
        let key = key.coordinate();
        let Ok(at) = self.parts.binary_search_by_key(&key, |part| part.key) else {
            return Ok(None);
        };
        let Some(part) = self.parts.get(at) else {
            return Ok(None);
        };
        read_part(self.blobs, part.blob, work).map(Some)
    }
}

/// Reads and decodes one staged payload within `work`.
pub fn read_part<T: WorthBinaryValue>(
    blobs: &BlobStore,
    blob: BlobRef,
    work: &Work,
) -> Result<T, Error> {
    let size = blob.length();
    work.charge(size.div_ceil(65536), worth_exec::ChargedBytes::new(size))?;
    let bytes = blobs.read_all(BlobId::from_bytes(blob.chunk_root()))?;
    Ok(decode_admitted(&bytes, DecodeBudget::STORED)?)
}

type Check = Arc<
    dyn Fn((&[u8], &[u8]), (&[BoundPart], &BlobStore), &Work) -> Result<(), Error> + Send + Sync,
>;

#[derive(Default, Clone)]
pub struct AnswerChecks {
    checks: BTreeMap<&'static str, Check>,
    invalid: Option<&'static str>,
}

impl AnswerChecks {
    pub fn register<A: WorthAnswer>(
        &mut self,
        check: impl Fn(
                &worth_query_decl::lowering::QuestionOf<A>,
                &A::Value,
                &UploadedParts<'_, A>,
                &Work,
            ) -> Result<(), AnswerRejection<RefusalOf<A>>>
            + Send
            + Sync
            + 'static,
    ) {
        let name = A::ROW_NAME;
        let run: Check = Arc::new(move |(question, value), (parts, blobs), work| {
            let question = decode_admitted(question, DecodeBudget::STORED)?;
            let value = decode_admitted(value, DecodeBudget::STORED)?;
            let parts = UploadedParts {
                parts,
                blobs,
                answer: PhantomData,
            };
            match check(&question, &value, &parts, work) {
                Ok(()) => Ok(()),
                Err(AnswerRejection(Rejection::Stopped(error))) => Err(error),
                Err(AnswerRejection(Rejection::Refused(reason))) => {
                    let refusal = AnswerRefusal::new(name, &reason)?;
                    Err(crate::error::error_from_inner(
                        crate::error::ErrorInner::AnswerRefused(Box::new(refusal)),
                    ))
                }
            }
        });
        let known = self.checks.insert(name, run).is_some();
        if known || !A::ENTITY.awaits_answer() {
            self.invalid = Some(name);
        }
    }

    /// Refuses a program with an answer a person or job supplies and no
    /// check for it: its values would land unexamined.
    pub fn admit(&self, program: &ProgramDecl) -> Result<(), Error> {
        if let Some(name) = self.invalid {
            return Err(Error::unsupported(
                name,
                "register one admit_answer check for an answer a person or job supplies",
            ));
        }
        let missing = (program.parts().entities.iter())
            .find(|entity| entity.awaits_answer() && !self.checks.contains_key(entity.name()));
        match missing {
            Some(entity) => Err(Error::unsupported(
                entity.name(),
                "a supplied answer needs its check; register it with HomeBuilder::admit_answer",
            )),
            None => Ok(()),
        }
    }

    /// Runs the check of answer `name`. A stop the check swallowed still
    /// outranks whatever it decided.
    pub fn run(
        &self,
        name: &'static str,
        content: (&[u8], &[u8]),
        parts: (&[BoundPart], &BlobStore),
        work: &Work,
    ) -> Result<(), Error> {
        let check = (self.checks.get(name)).ok_or(Error::undeclared(name))?;
        let decided = check(content, parts, work);
        work.require_running()?;
        decided
    }
}

/// Stored metadata of one asked answer row.
pub struct Asking {
    branch: worth_id::BranchId,
    asker: worth_id::EntityId,
    basis: [u8; 32],
    until: Option<worth_value::Timestamp>,
    value: Option<worth_value::RawBytes>,
    question: worth_value::RawBytes,
    family: worth_value::RawBytes,
    evidence: Vec<worth_value::Value>,
}

/// An open question one attempt is supplying the value of, with the parts
/// bound to it so far, and the budget its check judges them within.
pub struct Supplying<A: WorthAnswer> {
    row: worth_query_decl::EntityRef<A>,
    asking: Asking,
    parts: Vec<BoundPart>,
    work: Work,
}

impl<A: WorthAnswer> Supplying<A> {
    pub fn row(&self) -> worth_query_decl::EntityRef<A> {
        self.row
    }

    /// The canonical column of the question as it was asked.
    pub fn question(&self) -> &[u8] {
        self.asking.question.as_bytes()
    }

    pub fn decode_question(&self) -> Result<worth_query_decl::lowering::QuestionOf<A>, Error> {
        Ok(decode_admitted(self.question(), DecodeBudget::STORED)?)
    }
}

/// Runtime-only constructor for [`Supplying`].
pub fn supplying_new<A: WorthAnswer>(
    row: worth_query_decl::EntityRef<A>,
    asking: Asking,
    work: Work,
) -> Supplying<A> {
    Supplying {
        row,
        asking,
        parts: Vec::new(),
        work,
    }
}

/// Runtime-only part recorder on [`Supplying`].
pub fn supplying_push_part<A: WorthAnswer>(open: &mut Supplying<A>, part: BoundPart) {
    open.parts.push(part);
}

/// Runtime-only destructor for [`Supplying`].
pub fn supplying_into_parts<A: WorthAnswer>(
    open: Supplying<A>,
) -> (worth_query_decl::EntityRef<A>, Asking, Vec<BoundPart>, Work) {
    (open.row, open.asking, open.parts, open.work)
}

/// Runtime-only constructor for [`Asking`].
pub fn asking_new(
    origin: (worth_id::BranchId, worth_id::EntityId, [u8; 32]),
    window: (
        Option<worth_value::Timestamp>,
        Option<worth_value::RawBytes>,
    ),
    content: (worth_value::RawBytes, worth_value::RawBytes),
    evidence: Vec<worth_value::Value>,
) -> Asking {
    Asking {
        branch: origin.0,
        asker: origin.1,
        basis: origin.2,
        until: window.0,
        value: window.1,
        question: content.0,
        family: content.1,
        evidence,
    }
}

pub fn asking_branch(asking: &Asking) -> worth_id::BranchId {
    asking.branch
}

pub fn asking_basis(asking: &Asking) -> [u8; 32] {
    asking.basis
}

pub fn asking_until(asking: &Asking) -> Option<worth_value::Timestamp> {
    asking.until
}

pub fn asking_value(asking: &Asking) -> Option<&worth_value::RawBytes> {
    asking.value.as_ref()
}

pub fn asking_question(asking: &Asking) -> &worth_value::RawBytes {
    &asking.question
}

pub fn asking_family(asking: &Asking) -> &worth_value::RawBytes {
    &asking.family
}

pub fn asking_into_family(asking: Asking) -> worth_value::RawBytes {
    asking.family
}

pub fn asking_evidence(asking: &Asking) -> &[worth_value::Value] {
    &asking.evidence
}

pub fn asking_set_value(asking: &mut Asking, value: Option<worth_value::RawBytes>) {
    asking.value = value;
}

pub fn asking_set_family(asking: &mut Asking, family: worth_value::RawBytes) {
    asking.family = family;
}

impl Asking {
    pub fn encode(self) -> Result<Vec<worth_value::Value>, Error> {
        let mut fields = vec![
            worth_value::Value::UInt(self.branch.get()),
            worth_value::Value::Entity(self.asker),
            worth_query_decl::lowering::encode_atomic(&self.basis)?,
            worth_query_decl::lowering::encode_atomic(&self.until)?,
            worth_query_decl::lowering::encode_atomic(&self.value)?,
            worth_value::Value::Bytes(self.question),
        ];
        fields.extend(self.evidence);
        Ok(vec![
            worth_query_decl::lowering::encode_atomic(&fields)?,
            worth_value::Value::Bytes(self.family),
        ])
    }

    pub fn decode(
        payload: &worth_value::Value,
        family: &worth_value::Value,
    ) -> Result<Self, Error> {
        let mut fields: Vec<worth_value::Value> =
            worth_query_decl::lowering::decode_atomic(payload)?;
        let evidence = fields.split_off(fields.len().min(6));
        let (
            [worth_value::Value::UInt(branch), worth_value::Value::Entity(asker), basis, until, value, worth_value::Value::Bytes(question)],
            worth_value::Value::Bytes(family),
        ) = (fields.as_slice(), family)
        else {
            return Err(worth_relational::Error::Corrupt("answer evidence").into());
        };
        Ok(Self {
            branch: worth_id::BranchId::new(*branch),
            asker: *asker,
            basis: worth_query_decl::lowering::decode_atomic(basis)?,
            until: worth_query_decl::lowering::decode_atomic(until)?,
            value: worth_query_decl::lowering::decode_atomic(value)?,
            question: question.clone(),
            family: family.clone(),
            evidence,
        })
    }
}
