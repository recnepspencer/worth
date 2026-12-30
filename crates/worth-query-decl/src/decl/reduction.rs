use crate::{EntityDecl, Error};
use std::any::TypeId;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct ReductionDecl {
    pub name: &'static str,
    pub group: &'static str,
    pub row: &'static EntityDecl,
    pub owner: &'static EntityDecl,
    pub via: u16,
    pub keys: &'static [u16],
    pub order: &'static [u16],
    pub leaf: &'static [u16],
    pub fingerprint: u64,
    pub signed: bool,
    pub(crate) kind: TypeId,
}

impl ReductionDecl {
    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub(crate) fn check(&self, entities: &[EntityDecl]) -> Result<(), Error> {
        let invalid = || {
            Error::invalid(
                self.name,
                "expected a group of the declared child and required local scalar fields",
            )
        };
        if !entities.contains(self.row)
            || !entities.contains(self.owner)
            || !self
                .row
                .disclosure_owner()
                .is_some_and(|d| d.owner() == self.owner.name() && d.via() == usize::from(self.via))
            || !(1..=4).contains(&self.keys.len())
            || self.leaf.is_empty()
        {
            return Err(invalid());
        }
        for &i in self.keys.iter().chain(self.order).chain(self.leaf) {
            let f = self
                .row
                .field_decls()
                .get(usize::from(i))
                .ok_or_else(invalid)?;
            let s = f.shape();
            if s.is_optional()
                || s.is_multikey()
                || f.members().is_some()
                || f.formula().is_some()
                || f.is_derived()
                || s.kind() == crate::ValueKind::Secret
                || s.merge() == crate::MergeLaw::DeltaSum
                || (self.keys.contains(&i) || self.order.contains(&i))
                    && (!s.kind().is_ordered()
                        || !s.is_key()
                        || s.policy() != crate::FieldPolicy::Open)
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}
