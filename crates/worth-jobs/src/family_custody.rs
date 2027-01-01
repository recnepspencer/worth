//! One publisher for direct and staged families. Resolve the whole custody
//! set in the admitting transaction, using only the question's layout.

use crate::admit::SupplyWriter;
use crate::supply::SupplyFamily;
use crate::uploads::{JobBlob, JobBlobs};
use crate::{
    kernel, Error, FamilyManifest, JobAdmission, JobDispatch, JobHost, JobLeaseToken, JobProgram,
    ValueOf, WorthJob,
};
use std::marker::PhantomData;
use worth_query_decl::lowering::{Declares, Effect, Entity, FamilyAnswer, FamilyPart, PartKey};
use worth_query_host::Draft;
use worth_query_ops::{OpsDraftExt, PlatformRecordGrant, Supplying};
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

type Key<A> = <<A as FamilyAnswer>::Part as FamilyPart>::Key;
type Payload<A> = <<A as FamilyAnswer>::Part as FamilyPart>::Payload;

/// Worker-held references to this answer's packed uploads.
///
/// ```
/// use worth_jobs::Parts;
/// use worth_query_decl::lowering::{FamilyAnswer, PartLayout};
/// use worth_query_decl::{BlobField, EntityRef, Error, EvidenceRef, WorthEntity};
///
/// #[derive(WorthEntity)]
/// #[worth(name = "mesh.model")]
/// pub struct Model {
///     pub steps: u64,
/// }
///
/// /// What the solver is told, and so all its blocks can depend on.
/// #[derive(worth_query_decl::WorthRecipe)]
/// #[worth(name = "mesh.solve", question = EntityRef<Model>,
///         reads(Model::STEPS),
///         memo(Model::STEPS), output = u64)]
/// pub struct Solve;
///
/// #[derive(WorthEntity)]
/// #[worth(name = "mesh.run", answers = Solve)]
/// pub struct Run {
///     pub model: EntityRef<Model>,
///     #[worth(evidence)]
///     pub asked: EvidenceRef<Solve>,
///     #[worth(answer = job)]
///     pub residual: Option<u64>,
/// }
///
/// #[derive(WorthEntity)]
/// #[worth(name = "mesh.block", part_of = Run, key(step, region))]
/// pub struct Block {
///     pub run: EntityRef<Run>,
///     pub step: u32,
///     pub region: u32,
///     pub nodes: u64,
///     #[worth(payload)]
///     pub field: BlobField<u64>,
/// }
///
/// impl FamilyAnswer for Run {
///     type Part = Block;
///     fn layout(steps: &u64) -> Result<Vec<PartLayout<Block>>, Error> {
///         Ok((0..*steps as u32).map(|step| ((step, 0), (8,))).collect())
///     }
/// }
///
/// let pack = Parts::<Run>::pack(&[((0, 0), 49), ((1, 0), 67)])?;
/// assert!(pack.starts_with(b"WFP\x01"));
/// # Ok::<(), worth_jobs::Error>(())
/// ```
pub struct Parts<A: FamilyAnswer> {
    handles: Vec<JobBlob>,
    answer: PhantomData<fn() -> A>,
}

impl<A: FamilyAnswer> Parts<A> {
    pub fn new(handles: Vec<JobBlob>) -> Self {
        Self {
            handles,
            answer: PhantomData,
        }
    }

    /// Encode one typed v1 pack for `JobHost::upload`.
    pub fn pack(entries: &[(Key<A>, Payload<A>)]) -> Result<Vec<u8>, Error> {
        crate::family::encode_pack(
            entries
                .iter()
                .map(|(key, payload)| Ok((key.coordinate(), encode_column(payload)?.into_vec()))),
        )
    }

    /// The output bytes of a remote `JobCompletion`. The replay digest
    /// covers both the typed value and the complete handle list.
    pub fn encode(self, value: &A::Value) -> Result<Vec<u8>, Error> {
        encode_result(value, self.handles)
    }
}

pub(crate) fn encode_result(
    value: &impl worth_value::WorthBinaryValue,
    handles: Vec<JobBlob>,
) -> Result<Vec<u8>, Error> {
    let value = RawBytes::try_new(encode_column(value)?.into_vec())?;
    Ok(encode_column(&(value, handles))?.into_vec())
}

struct FamilyValueWriter<'a, J: WorthJob<Answer: FamilyAnswer>> {
    value: &'a ValueOf<J>,
    handles: &'a [JobBlob],
}

impl<P, J> SupplyWriter<P, J, SupplyFamily<J>> for FamilyValueWriter<'_, J>
where
    P: JobProgram
        + Declares<Entity, J::Answer>
        + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
    J: WorthJob<Answer: FamilyAnswer>,
{
    fn write(
        &mut self,
        draft: &mut Draft<'_, P, SupplyFamily<J>>,
        open: Supplying<J::Answer>,
        custody: &JobBlobs,
        grant: &PlatformRecordGrant<P>,
    ) -> Result<(), Error> {
        custody.publish_family::<J, P>(draft, open, self.handles, self.value, grant)
    }
}

impl<P: JobProgram> JobHost<P> {
    /// Supplies `value` with every part it came in, as [`Self::complete`]
    /// supplies a value alone: one commit lands them all, or none.
    pub fn complete_with<J: WorthJob<Answer: FamilyAnswer>>(
        &self,
        token: JobLeaseToken,
        value: &ValueOf<J>,
        parts: Parts<J::Answer>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Effect, JobDispatch<J>>
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
    {
        self.complete_packed::<J>(token, &parts.encode(value)?)
    }

    pub(crate) fn complete_packed<J: WorthJob<Answer: FamilyAnswer>>(
        &self,
        token: JobLeaseToken,
        encoded: &[u8],
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Effect, JobDispatch<J>>
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
    {
        let (value, handles): (RawBytes, Vec<JobBlob>) =
            decode_admitted(encoded, DecodeBudget::STORED)?;
        let value = decode_admitted(value.as_bytes(), DecodeBudget::STORED)?;
        let mut writer = FamilyValueWriter::<J> {
            value: &value,
            handles: &handles,
        };
        self.admit_result::<J, SupplyFamily<J>, _>(token, encoded, true, &mut writer)
    }
}

impl JobBlobs {
    /// The uploads `handles` name, in key order. They must be the attempt's
    /// whole custody, each once.
    fn spend(
        &self,
        handles: &[JobBlob],
    ) -> Result<Vec<(crate::PartIdentity, worth_query_host::StagedBlobId)>, Error> {
        if !kernel::bound_uploads(handles.len(), self.uploads.len()) {
            return Err(Error::PartsMismatch);
        }
        let mut unused = handles.to_vec();
        let mut pairs = Vec::new();
        for slot in &self.uploads {
            let handle = slot.handle()?;
            let i = unused
                .iter()
                .position(|h| *h == handle)
                .ok_or(Error::PartsMismatch)?;
            unused.swap_remove(i);
            if slot.parts.len() != slot.tickets.len() {
                return Err(Error::PartsMismatch);
            }
            pairs.extend(slot.parts.iter().copied().zip(slot.tickets.iter().copied()));
        }
        pairs.sort_unstable_by_key(|(p, _)| p.key);
        Ok(pairs)
    }

    fn publish_family<J: WorthJob<Answer: FamilyAnswer>, P>(
        &self,
        draft: &mut Draft<'_, P, SupplyFamily<J>>,
        mut open: Supplying<J::Answer>,
        handles: &[JobBlob],
        value: &ValueOf<J>,
        permit: &PlatformRecordGrant<P>,
    ) -> Result<(), Error>
    where
        P: crate::JobProgram
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
    {
        let pairs = self.spend(handles)?;
        let layout = <J::Answer as FamilyAnswer>::layout(&open.decode_question()?)?;
        let expected = layout
            .iter()
            .map(|(key, _)| key.coordinate())
            .collect::<Vec<_>>();
        let manifest = FamilyManifest::seal(&expected, pairs.iter().map(|(p, _)| *p).collect())?;
        let owner = open.row();
        let (mut attached, mut exact) = (0, true);
        for ((part, ticket), at) in pairs.into_iter().zip(layout) {
            let row = draft
                .supply_part::<<J::Answer as FamilyAnswer>::Part>(permit, &mut open, at, ticket)?;
            exact &= matches_part(&row, owner, &part);
            attached += 1;
        }
        if !kernel::visible(expected.len(), attached, exact) {
            return Err(Error::PartsMismatch);
        }
        let directory = RawBytes::try_new(encode_column(&manifest)?.into_vec())?;
        Ok(draft.supply_answer(permit, open, value, directory)?)
    }
}

fn matches_part<C: FamilyPart>(
    row: &C,
    owner: worth_query_decl::EntityRef<C::Owner>,
    part: &crate::PartIdentity,
) -> bool {
    row.payload().is_some_and(|field| {
        kernel::member(
            row.owner() == owner,
            row.key().coordinate() == part.key,
            field.blob().content_digest() == part.digest,
            field.blob().length(),
            part.bytes,
        )
    })
}

mod read;
pub use read::{release_parts, require_family, HistoricalChunk, ReadPin};
