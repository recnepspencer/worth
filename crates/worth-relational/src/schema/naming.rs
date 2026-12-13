use super::SplitLabel;
use crate::Error;
use worth_value::WorthBinaryValue;

impl super::Schema {
    /// Builds a typed side selection with the same rule used to mint it.
    pub fn split_label<D: WorthBinaryValue + Eq>(
        &self,
        scheme: u32,
        role: u16,
        value: &D,
    ) -> Result<SplitLabel, Error> {
        Ok(self.scheme(scheme)?.label(role, value)?)
    }
}
