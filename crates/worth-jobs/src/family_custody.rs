//! Admission writes ordinary declared entities, so intake isolation, WAL
//! publication, disclosure and history retention all use the normal owners.
use crate::family::{content, FamilyManifest, PartIdentity};
use crate::{kernel, Error, JobBlob, JobBlobs};
use worth_query_decl::{
    AllOpen, BlobField, ClassChild, Declares, Entity, EntityRef, FieldRef, FieldType,
    WorthBinaryValue, WritableField, Writes, WritesField,
};
use worth_query_host::{Draft, PinnedSnapshot, SnapshotRead};

/// Maps declared class rows to custody. Only the owner supplies standing.
/// The payload slot must be empty on creation and is attached by admission.
// v2-guard: law-trait
pub trait FamilyPart<const I: u16>: ClassChild + WritableField<I> {
    type Payload: WorthBinaryValue + FieldType;
    const PAYLOAD: FieldRef<Self, Option<BlobField<Self::Payload>>, I>;
    fn child(owner: EntityRef<Self::Owner>, identity: PartIdentity) -> Self;
    fn manifest(owner: &Self::Owner) -> &FamilyManifest;
    fn active(owner: &Self::Owner) -> bool;
}

impl JobBlobs {
    /// Spend the entire attempt's packed custody in the existing admission
    /// draft. The promised keys come from the job's trusted input layout.
    pub fn publish_family<C, const I: u16, P, A>(
        &self,
        draft: &mut Draft<'_, P, A>,
        handles: &[JobBlob],
        expected: &[u64],
        owner: impl FnOnce(FamilyManifest) -> C::Owner,
    ) -> Result<EntityRef<C::Owner>, Error>
    where
        C: FamilyPart<I>,
        P: Declares<Entity, C> + Declares<Entity, C::Owner>,
        A: Writes<C::Owner> + Writes<C> + WritesField<C, I>,
    {
        self.begin_family()?;
        if handles.len() != self.uploads.len() {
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
        let manifest = FamilyManifest::seal(expected, pairs.iter().map(|(p, _)| *p).collect())?;
        let row = owner(manifest.clone());
        let exact = C::manifest(&row) == &manifest;
        let active = C::active(&row);
        let id = draft.insert(row)?;
        let mut attached = 0;
        for (part, ticket) in pairs {
            let child =
                draft.insert_class_child_keyed(id, &part.key.to_le_bytes(), C::child(id, part))?;
            draft.attach_blob(child, C::PAYLOAD, ticket)?;
            let blob = draft
                .field(child, C::PAYLOAD)?
                .flatten()
                .ok_or(Error::PartUnavailable)?;
            if blob.blob().content_digest() != part.digest || blob.blob().length() != part.bytes {
                return Err(Error::PartsMismatch);
            }
            attached += 1;
        }
        if !kernel::visible(expected.len(), attached, exact, active) {
            return Err(Error::PartsMismatch);
        }
        self.finish_family();
        Ok(id)
    }
}

fn verified_bytes<C: FamilyPart<I>, const I: u16, P: Declares<Entity, C>>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    part: &PartIdentity,
) -> Result<Vec<u8>, Error> {
    let child = pin
        .class_child_keyed::<C>(owner, &part.key.to_le_bytes())?
        .ok_or(Error::PartUnavailable)?;
    let reader = pin
        .open_blob(child, C::PAYLOAD)?
        .ok_or(Error::PartUnavailable)?;
    if !(1..=4 << 20).contains(&part.bytes)
        || reader.len() != part.bytes
        || reader.content_digest() != part.digest
    {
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
    Ok(bytes)
}

/// Open only the named child on this pin, returning bytes after verification.
pub fn open_part<C, const I: u16, P>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
    key: u64,
) -> Result<Vec<u8>, Error>
where
    C: FamilyPart<I>,
    C::Owner: AllOpen,
    P: Declares<Entity, C> + Declares<Entity, C::Owner>,
{
    let row = pin.row(owner)?;
    let manifest = C::manifest(&row);
    if !C::active(&row) || !manifest.valid()? {
        return Err(Error::PartUnavailable);
    }
    let i = manifest
        .entries()
        .binary_search_by_key(&key, |p| p.key)
        .map_err(|_| Error::PartUnavailable)?;
    let part = manifest.entries().get(i).ok_or(Error::PartUnavailable)?;
    let bytes = verified_bytes::<C, I, P>(pin, owner, part)?;
    // Re-fence after IO before releasing the buffer.
    pin.row(owner)?;
    Ok(bytes)
}

/// Check every required payload on one snapshot. Never return a partial set.
pub fn require_family<C, const I: u16, P>(
    pin: &PinnedSnapshot<P>,
    owner: EntityRef<C::Owner>,
) -> Result<(), Error>
where
    C: FamilyPart<I>,
    C::Owner: AllOpen,
    P: Declares<Entity, C> + Declares<Entity, C::Owner>,
{
    let row = pin.row(owner)?;
    let manifest = C::manifest(&row);
    let entries = manifest.entries();
    let standing = C::active(&row) && manifest.valid()?;
    let mut verified = 0;
    if standing {
        for part in entries {
            match verified_bytes::<C, I, P>(pin, owner, part) {
                Ok(_) => verified += 1,
                Err(Error::PartUnavailable) => break,
                Err(error) => return Err(error),
            }
        }
    }
    if !kernel::rely(standing, entries.len(), verified) {
        return Err(Error::PartUnavailable);
    }
    pin.row(owner)?;
    Ok(())
}

/// Retired owners keep every identity. Clear selected payload slots in one
/// action. Older pins and retained history continue to hold their own bytes.
pub fn release_parts<C, const I: u16, P, A>(
    draft: &mut Draft<'_, P, A>,
    owner: EntityRef<C::Owner>,
    keys: &[u64],
) -> Result<(), Error>
where
    C: FamilyPart<I>,
    P: Declares<Entity, C> + Declares<Entity, C::Owner>,
    A: WritesField<C, I>,
{
    let row = draft.row(owner)?;
    let manifest = C::manifest(&row);
    if C::active(&row) || !manifest.valid()? || !kernel::merge_coordinates(keys, keys) {
        return Err(Error::PartsMismatch);
    }
    for &key in keys {
        if manifest
            .entries()
            .binary_search_by_key(&key, |p| p.key)
            .is_err()
        {
            return Err(Error::PartsMismatch);
        }
        let child = draft
            .class_child_keyed::<C>(owner, &key.to_le_bytes())?
            .ok_or(Error::PartUnavailable)?;
        draft.clear(child, C::PAYLOAD)?;
    }
    Ok(())
}
