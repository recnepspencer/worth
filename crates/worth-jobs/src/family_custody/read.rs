//! All reads use the offered snapshot, including the disclosure fence after IO.
use super::{matches_part, FamilyAnswer, PackedPart};
use crate::{family::content, kernel, Error, PartIdentity};
use std::ops::RangeBounds;
use worth_query_decl::{
    BlobField, Declares, Entity, EntityRef, FamilyPart, FieldType, PartKey, WorthBinaryValue,
    Writes,
};
use worth_query_host::{Draft, PinnedSnapshot, Shown, SnapshotRead};
use worth_value::{decode_admitted, DecodeBudget};

/// Inspection only. A retired payload carries no current-answer standing.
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
        key: C::Key,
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
        range: impl RangeBounds<C::Key>,
    ) -> Result<Vec<C>, Error>
    where
        C::Owner: FamilyAnswer<Part = C>,
        P: Declares<Entity, C> + Declares<Entity, C::Owner>,
    {
        let pin = self.snapshot();
        let row = answer(pin, owner, false)?;
        let mut page = Vec::new();
        for entry in row.manifest.entries() {
            let key = C::Key::from_coordinate(entry.key).ok_or(Error::PartUnavailable)?;
            if range.contains(&key) {
                page.push(member::<C, P>(pin, owner, entry)?.1);
            }
        }
        answer(pin, owner, false)?;
        Ok(page)
    }

    /// Opt in to inspecting a retained, retired payload.
    fn historical_part<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: C::Key,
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

// Reading the directory must never materialize unrelated answer fields.
struct Directory<A> {
    manifest: crate::FamilyManifest,
    active: bool,
    owner: std::marker::PhantomData<fn() -> A>,
}

impl<A: FamilyAnswer> worth_query_decl::WorthProjection for Directory<A> {
    type Of = A;
    const FIELDS: &'static [usize] = &[A::MANIFEST_FIELD.index(), A::ACTIVE_FIELD.index()];

    fn from_slots(
        slots: &[Option<worth_query_decl::Value>],
    ) -> Result<Self, worth_query_decl::Error> {
        Ok(Self {
            manifest: crate::FamilyManifest::read_slot(
                slots.first().and_then(Option::as_ref),
                "manifest",
            )?,
            active: bool::read_slot(slots.get(1).and_then(Option::as_ref), "active")?,
            owner: std::marker::PhantomData,
        })
    }
}

fn answer<A: FamilyAnswer, P: Declares<Entity, A>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<A>,
    historical: bool,
) -> Result<Directory<A>, Error> {
    let row = pin
        .project_many::<Directory<A>>(&[owner])?
        .pop()
        .map(|(_, row)| row);
    if !kernel::access(
        row.is_some(),
        row.as_ref()
            .map(|r| r.manifest.valid())
            .transpose()?
            .unwrap_or(false),
        row.as_ref().is_some_and(|r| r.active),
        historical,
    ) {
        return Err(Error::PartUnavailable);
    }
    row.ok_or(Error::PartUnavailable)
}

fn member<C: FamilyPart, P: Declares<Entity, C>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    entry: &PartIdentity,
) -> Result<(EntityRef<C>, C), Error> {
    let id = pin
        .class_child_keyed::<C>(owner, &entry.key.to_le_bytes())?
        .ok_or(Error::PartUnavailable)?;
    let row = pin
        .get(id)?
        .filter(|r| matches_part(r, owner, entry))
        .ok_or(Error::PartUnavailable)?;
    Ok((id, row))
}

fn read_one<C: FamilyPart, P>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    key: C::Key,
    historical: bool,
) -> Result<(PartIdentity, C::Payload), Error>
where
    C::Owner: FamilyAnswer<Part = C>,
    P: Declares<Entity, C> + Declares<Entity, C::Owner>,
{
    let row = answer(pin, owner, historical)?;
    let entries = row.manifest.entries();
    let index = entries
        .binary_search_by_key(&key.coordinate(), |part| part.key)
        .map_err(|_| Error::PartUnavailable)?;
    let part = entries.get(index).ok_or(Error::PartUnavailable)?;
    let value = verified::<C, P>(pin, owner, part)?;
    answer(pin, owner, historical)?;
    Ok((*part, value))
}

fn verified<C: FamilyPart, P: Declares<Entity, C>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    part: &PartIdentity,
) -> Result<C::Payload, Error> {
    let (child, _) = member::<C, P>(pin, owner, part)?;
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
    let row = answer(pin, owner, false)?;
    let entries = row.manifest.entries();
    let mut count = 0;
    for part in entries {
        match verified::<A::Part, P>(pin, owner, part) {
            Ok(_) => count += 1,
            Err(Error::PartUnavailable) => break,
            Err(other) => return Err(other),
        }
    }
    let current = answer(pin, owner, false)?;
    if !kernel::rely(current.active, entries.len(), count) {
        return Err(Error::PartUnavailable);
    }
    Ok(())
}

/// Clear selected optional slots on a retired owner, preserving identities.
/// Earlier pins and retained history keep their own references.
pub fn release_parts<R, T, P, A>(
    draft: &mut Draft<'_, P, A>,
    owner: EntityRef<R>,
    keys: &[<R::Part as FamilyPart>::Key],
) -> Result<(), Error>
where
    R: FamilyAnswer,
    R::Part: FamilyPart<Slot = Option<BlobField<T>>, Payload = T>,
    T: WorthBinaryValue + FieldType,
    P: Declares<Entity, R::Part> + Declares<Entity, R>,
    A: Writes<R::Part>,
{
    let row = draft.row(owner)?;
    let manifest = row.manifest();
    let keys = keys.iter().map(|key| key.coordinate()).collect::<Vec<_>>();
    if !kernel::access(true, manifest.valid()?, row.active(), true)
        || !kernel::merge_coordinates(&keys, &keys)
    {
        return Err(Error::PartsMismatch);
    }
    let mut children = Vec::new();
    for key in keys {
        manifest
            .entries()
            .binary_search_by_key(&key, |p| p.key)
            .map_err(|_| Error::PartsMismatch)?;
        children.push(
            draft
                .class_child_keyed::<R::Part>(owner, &key.to_le_bytes())?
                .ok_or(Error::PartUnavailable)?,
        );
    }
    for child in children {
        draft.release_output_part(PackedPart(()), child)?;
    }
    Ok(())
}
