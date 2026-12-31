//! All reads use the offered snapshot, including the disclosure fence after IO.
use super::matches_part;

use crate::{family::content, kernel, Error, FamilyManifest, JobAnswered, PartIdentity};
use std::ops::RangeBounds;
use worth_query_decl::lowering::{
    Declares, Entity, FamilyAnswer, FamilyPart, FieldType, PartKey, Writes,
};
use worth_query_decl::{BlobField, EntityRef, WorthBinaryValue};
use worth_query_host::{Draft, PinnedSnapshot, Shown, SnapshotRead};
use worth_query_ops::{OpsDraftExt, PinnedSnapshotOpsExt};
use worth_value::{decode_admitted, DecodeBudget, RawBytes};

/// Inspection only. A part of a retired answer carries no current-answer standing.
// v2-guard: plain-data
pub struct HistoricalChunk<T> {
    pub identity: PartIdentity,
    pub value: T,
}

/// Typed family reads on a session pin or the exact snapshot of a shown review.
// v2-guard: law-trait
pub trait ReadPin<P> {
    #[doc(hidden)]
    fn snapshot(&self) -> &PinnedSnapshot<P>;

    /// Verify and decode exactly one independently held payload.
    fn part<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<C::Payload, Error>
    where
        C::Owner: FamilyAnswer<Part = C>,
        P: Declares<Entity, C> + Declares<Entity, C::Owner>,
    {
        read_one::<C, P>(self.snapshot(), owner, key, false).map(|(_, value)| value)
    }

    /// Read only the disclosed rows in this coordinate range, in key order.
    /// The directory bounds each page to at most 340 rows.
    fn parts<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        range: impl RangeBounds<<C as FamilyPart>::Key>,
    ) -> Result<Vec<C>, Error>
    where
        C::Owner: FamilyAnswer<Part = C>,
        P: Declares<Entity, C> + Declares<Entity, C::Owner>,
    {
        let pin = self.snapshot();
        let manifest = directory(pin, owner, false)?;
        let mut page = Vec::new();
        for entry in manifest.entries() {
            let key = <<C as FamilyPart>::Key>::from_coordinate(entry.key)
                .ok_or(Error::PartUnavailable)?;
            if range.contains(&key) {
                page.push(member::<C, P>(pin, owner, entry, key)?.1);
            }
        }
        directory(pin, owner, false)?;
        Ok(page)
    }

    /// Every coordinate, digest and length of a current answer's parts,
    /// without reading a payload.
    fn manifest<A: FamilyAnswer>(&self, owner: EntityRef<A>) -> Result<FamilyManifest, Error>
    where
        P: Declares<Entity, A>,
    {
        directory(self.snapshot(), owner, false)
    }

    /// Opt in to inspecting a retained part of a retired answer.
    fn historical_part<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<HistoricalChunk<C::Payload>, Error>
    where
        C::Owner: FamilyAnswer<Part = C>,
        P: Declares<Entity, C> + Declares<Entity, C::Owner>,
    {
        let (identity, value) = read_one::<C, P>(self.snapshot(), owner, key, true)?;
        Ok(HistoricalChunk { identity, value })
    }
}

impl<P> ReadPin<P> for PinnedSnapshot<P> {
    fn snapshot(&self) -> &PinnedSnapshot<P> {
        self
    }
}
impl<P> ReadPin<P> for Shown<P> {
    fn snapshot(&self) -> &PinnedSnapshot<P> {
        self.pin()
    }
}

/// The directory of `owner`'s parts, while its answer stands, or once it
/// is retired for a `historical` reader. Everything else, a row this pin
/// may not see included, is the same refusal.
fn directory<A: FamilyAnswer, P: Declares<Entity, A>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<A>,
    historical: bool,
) -> Result<FamilyManifest, Error> {
    admitted(pin.answer_family(owner)?, historical)
}

fn admitted(found: Option<(bool, RawBytes)>, historical: bool) -> Result<FamilyManifest, Error> {
    let current = found.as_ref().is_some_and(|(current, _)| *current);
    let manifest = match &found {
        Some((_, bytes)) if !bytes.as_bytes().is_empty() => Some(
            decode_admitted::<FamilyManifest>(bytes.as_bytes(), DecodeBudget::STORED)
                .map_err(|_| Error::PartUnavailable)?,
        ),
        Some(_) | None => None,
    };
    let valid = match &manifest {
        Some(manifest) => manifest.valid()?,
        None => false,
    };
    if !kernel::access(found.is_some(), valid, current, historical) {
        return Err(Error::PartUnavailable);
    }
    manifest.ok_or(Error::PartUnavailable)
}

fn member<C: FamilyPart, P: Declares<Entity, C>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    entry: &PartIdentity,
    key: <C as FamilyPart>::Key,
) -> Result<(EntityRef<C>, C), Error> {
    let id = pin.part_ref::<C>(owner, key)?;
    let row = pin
        .get_row(id)?
        .filter(|r| matches_part(r, owner, entry))
        .ok_or(Error::PartUnavailable)?;
    Ok((id, row))
}

fn read_one<C: FamilyPart, P>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    key: <C as FamilyPart>::Key,
    historical: bool,
) -> Result<(PartIdentity, C::Payload), Error>
where
    C::Owner: FamilyAnswer<Part = C>,
    P: Declares<Entity, C> + Declares<Entity, C::Owner>,
{
    let manifest = directory(pin, owner, historical)?;
    let entries = manifest.entries();
    let index = entries
        .binary_search_by_key(&key.coordinate(), |part| part.key)
        .map_err(|_| Error::PartUnavailable)?;
    let part = entries.get(index).ok_or(Error::PartUnavailable)?;
    let value = verified::<C, P>(pin, owner, part)?;
    directory(pin, owner, historical)?;
    Ok((*part, value))
}

fn verified<C: FamilyPart, P: Declares<Entity, C>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    part: &PartIdentity,
) -> Result<C::Payload, Error> {
    let key = <<C as FamilyPart>::Key>::from_coordinate(part.key).ok_or(Error::PartUnavailable)?;
    let (child, _) = member::<C, P>(pin, owner, part, key)?;
    let reader = pin
        .open_blob(child, C::PAYLOAD)?
        .ok_or(Error::PartUnavailable)?;
    if reader.len() != part.bytes || reader.content_digest() != part.digest {
        return Err(Error::PartUnavailable);
    }
    let mut bytes = Vec::new();
    reader
        .visit_chunks(|chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })
        .map_err(|_| Error::PartUnavailable)?;
    if content(&bytes)? != part.digest {
        return Err(Error::PartUnavailable);
    }
    decode_admitted(&bytes, DecodeBudget::STORED).map_err(|_| Error::PartUnavailable)
}

/// Refuse reliance if any required attachment cannot be verified.
pub fn require_family<A: FamilyAnswer, P>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<A>,
) -> Result<(), Error>
where
    P: Declares<Entity, A> + Declares<Entity, A::Part>,
{
    let manifest = directory(pin, owner, false)?;
    let entries = manifest.entries();
    let mut count = 0;
    for part in entries {
        match verified::<A::Part, P>(pin, owner, part) {
            Ok(_) => count += 1,
            Err(Error::PartUnavailable) => break,
            Err(other) => return Err(other),
        }
    }
    let standing = directory(pin, owner, false).is_ok();
    if !kernel::rely(standing, entries.len(), count) {
        return Err(Error::PartUnavailable);
    }
    Ok(())
}

/// Clears the payloads at `keys` of a retired answer, keeping their
/// identities. Earlier pins and retained history keep their own references.
pub fn release_parts<R, T, P, A>(
    dispatcher: &crate::JobDispatcher<P>,
    draft: &mut Draft<'_, P, A>,
    owner: EntityRef<R>,
    keys: &[<R::Part as FamilyPart>::Key],
) -> Result<(), Error>
where
    R: FamilyAnswer,
    R::Part: FamilyPart<Slot = Option<BlobField<T>>, Payload = T, Permit = JobAnswered>,
    T: WorthBinaryValue + FieldType,
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Record, crate::JobRun>
        + Declares<Entity, R::Part>
        + Declares<Entity, R>,
    A: Writes<R::Part>,
{
    let manifest = admitted(draft.answer_family(owner)?, true).map_err(|_| Error::PartsMismatch)?;
    let coordinates = keys.iter().map(|key| key.coordinate()).collect::<Vec<_>>();
    if !kernel::merge_coordinates(&coordinates, &coordinates) {
        return Err(Error::PartsMismatch);
    }

    for (key, coordinate) in keys.iter().zip(coordinates) {
        manifest
            .entries()
            .binary_search_by_key(&coordinate, |p| p.key)
            .map_err(|_| Error::PartsMismatch)?;
        draft.release_output_part::<R::Part, T>(&dispatcher.0, owner, *key)?;
    }
    Ok(())
}
