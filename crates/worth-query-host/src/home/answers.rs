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
use crate::{Error, Work};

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
pub(crate) struct BoundPart {
    pub(crate) key: u64,
    pub(crate) blob: BlobRef,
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
pub(crate) fn read_part<T: WorthBinaryValue>(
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
pub(crate) struct AnswerChecks {
    checks: BTreeMap<&'static str, Check>,
    invalid: Option<&'static str>,
}

impl AnswerChecks {
    pub(crate) fn register<A: WorthAnswer>(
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
                    Err(Error::AnswerRefused(Box::new(refusal)))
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
    pub(crate) fn admit(&self, program: &ProgramDecl) -> Result<(), Error> {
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
    pub(crate) fn run(
        &self,
        name: &'static str,
        content: (&[u8], &[u8]),
        parts: (&[BoundPart], &BlobStore),
        work: &Work,
    ) -> Result<(), Error> {
        let check = (self.checks.get(name)).ok_or(Error::Undeclared { name })?;
        let decided = check(content, parts, work);
        work.require_running()?;
        decided
    }
}
