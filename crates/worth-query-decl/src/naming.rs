//! Persistent naming: the typed roles and discriminators a naming scheme
//! declares. The spine alone mints the names they key.

use worth_value::WorthBinaryValue;

/// The roles a persistent name can play, each with an explicit, stable tag.
// v2-guard: law-trait
pub trait WorthNameRole: Copy + Eq + 'static {
    /// The persisted namespace of the role set.
    const NAMESPACE: &'static str;
    /// Every `(tag, name)` pair, in declaration order.
    const ROLES: &'static [(u16, &'static str)];

    fn tag(self) -> u16;

    fn from_tag(tag: u16) -> Option<Self>;
}

/// The value that tells apart siblings playing the same role under one
/// parent. Its canonical bytes enter the name, so it is a
/// [`WorthBinaryValue`] and ordered.
// v2-guard: law-trait
pub trait WorthNameDiscriminator: WorthBinaryValue + Ord {
    type Role: WorthNameRole;
}
