//! One publisher for direct and staged families. Resolve the whole custody
//! set in the admitting transaction, using only the dispatched layout.
use crate::{
    kernel, Error, FamilyManifest, JobAdmission, JobBlob, JobBlobs, JobDispatch, JobHost,
    JobLeaseToken, JobProgram, JobRun, WorthJob,
};
use std::marker::PhantomData;
use worth_query_decl::{
    Action, AllOpen, Declares, Effect, Entity, FamilyPart, FamilyRoot, FieldRef, PartKey, Writes,
};
use worth_query_host::{Draft, EffectPayload, ScopeKey};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes};

/// The class root supplies the sole manifest and standing.
// v2-guard: law-trait
pub trait FamilyAnswer: AllOpen + FamilyRoot<Permit = PackedPart> {
    type Part: FamilyPart<Owner = Self, Permit = PackedPart>;
    const MANIFEST_FIELD: FieldRef<Self, FamilyManifest>;
    fn manifest(&self) -> &FamilyManifest;
    fn active(&self) -> bool;
}

type Key<A> = <<A as FamilyAnswer>::Part as FamilyPart>::Key;
type Metadata<A> = <<A as FamilyAnswer>::Part as FamilyPart>::Metadata;
type Payload<A> = <<A as FamilyAnswer>::Part as FamilyPart>::Payload;

/// Bind this job to its answer. Coordinates and inline metadata come
/// from the dispatch, independently of what the worker sends back.
// v2-guard: law-trait
pub trait FamilyJob: WorthJob {
    type Answer: FamilyAnswer;
    fn scope(input: &Self::Input) -> ScopeKey;
    fn layout(
        input: &Self::Input,
    ) -> Result<Vec<(Key<Self::Answer>, Metadata<Self::Answer>)>, Error>;
    fn answer(
        input: &Self::Input,
        output: &Self::Output,
        manifest: FamilyManifest,
    ) -> Result<Self::Answer, Error>;
}

/// Constructor private to packed publication and selective release.
#[doc(hidden)]
pub struct PackedPart(());

/// Worker-held references to this answer's packed uploads.
///
/// ```
/// use worth_jobs::{FamilyManifest, Parts};
/// use worth_query_decl::{BlobField, EntityRef, WorthSchema};
///
/// #[derive(WorthSchema)]
/// #[worth(entity = "mesh.run", family = Block)]
/// pub struct Run {
///     pub manifest: FamilyManifest,
///     pub active: bool,
/// }
///
/// #[derive(WorthSchema)]
/// #[worth(entity = "mesh.block", part_of = Run, key(step, region))]
/// pub struct Block {
///     pub run: EntityRef<Run>,
///     pub step: u32,
///     pub region: u32,
///     pub nodes: u64,
///     #[worth(payload)]
///     pub field: BlobField<u64>,
/// }
///
/// let pack = Parts::<Run>::pack(&[((0, 2), 49), ((1, 0), 67)])?;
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
    /// covers both the typed result and the complete handle list.
    pub fn encode<J: FamilyJob<Answer = A>>(self, value: &J::Output) -> Result<Vec<u8>, Error> {
        let value = InlineBytes::try_new(encode_column(value)?.into_vec())?;
        Ok(encode_column(&(value, self.handles))?.into_vec())
    }
}

impl<P: JobProgram> JobHost<P> {
    /// Publish the answer and every keyed attachment in the job's admission.
    pub fn complete_with<J: FamilyJob>(
        &self,
        token: JobLeaseToken,
        value: &J::Output,
        parts: Parts<J::Answer>,
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit>
            + Declares<Effect, JobDispatch<J>>
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
        J::Admit: Writes<JobRun> + Writes<J::Answer> + Writes<<J::Answer as FamilyAnswer>::Part>,
    {
        self.complete_packed::<J>(token, &parts.encode::<J>(value)?)
    }

    pub(crate) fn complete_packed<J: FamilyJob>(
        &self,
        token: JobLeaseToken,
        encoded: &[u8],
    ) -> Result<JobAdmission, Error>
    where
        P: Declares<Action, J::Admit>
            + Declares<Effect, JobDispatch<J>>
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
        J::Admit: Writes<JobRun> + Writes<J::Answer> + Writes<<J::Answer as FamilyAnswer>::Part>,
    {
        let effect = token.effect();
        let job = token.job();
        self.admit_result::<J>(token, encoded, true, |draft, custody| {
            let (value, handles): (InlineBytes, Vec<JobBlob>) =
                decode_admitted(encoded, DecodeBudget::STORED)?;
            let value = decode_admitted(value.as_bytes(), DecodeBudget::STORED)?;
            let record = self.home().effects().effect(effect)?;
            let (EffectPayload::Inline(bytes) | EffectPayload::WithInputs(bytes, _)) =
                &record.intent().payload
            else {
                return Err(Error::Corrupt);
            };
            let dispatch =
                decode_admitted::<JobDispatch<J>>(bytes.as_bytes(), DecodeBudget::STORED)?;
            if !kernel::bound_uploads(dispatch.job() == job, handles.len(), custody.uploads.len()) {
                return Err(Error::PartsMismatch);
            }
            custody.publish_family::<J, P>(draft, &handles, dispatch.input(), &value)
        })
    }
}

impl JobBlobs {
    fn publish_family<J: FamilyJob, P>(
        &self,
        draft: &mut Draft<'_, P, J::Admit>,
        handles: &[JobBlob],
        input: &J::Input,
        value: &J::Output,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, J::Answer> + Declares<Entity, <J::Answer as FamilyAnswer>::Part>,
        J::Admit: Writes<J::Answer> + Writes<<J::Answer as FamilyAnswer>::Part>,
    {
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
        let layout = J::layout(input)?;
        let expected = layout
            .iter()
            .map(|(key, _)| key.coordinate())
            .collect::<Vec<_>>();
        let manifest = FamilyManifest::seal(&expected, pairs.iter().map(|(p, _)| *p).collect())?;
        let row = J::answer(input, value, manifest.clone())?;
        let exact = row.manifest() == &manifest;
        let active = row.active();
        let draft = draft.in_scope(J::scope(input));
        let id = draft.insert_output_answer(PackedPart(()), row)?;
        let mut attached = 0;
        for ((part, ticket), (key, metadata)) in pairs.into_iter().zip(layout) {
            let child = draft.insert_output_part::<<J::Answer as FamilyAnswer>::Part>(
                PackedPart(()),
                id,
                key,
                metadata,
                ticket,
            )?;
            if !matches_part(&child, id, &part) {
                return Err(Error::PartsMismatch);
            }
            attached += 1;
        }
        if !kernel::visible(expected.len(), attached, exact, active) {
            return Err(Error::PartsMismatch);
        }
        Ok(())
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
