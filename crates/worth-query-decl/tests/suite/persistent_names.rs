//! Persistent name roles keep the explicit tags they are declared with:
//! the tag, not the variant's position, is what a stored name holds.

use worth_query_decl::advanced_naming::WorthNameRole;
use worth_query_decl::lowering::WorthNameRole as _;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "outline.parts")]
#[repr(u16)]
pub enum Part {
    Heading = 1,
    Paragraph = 2,
}

#[test]
fn persistent_name_roles_keep_their_explicit_tags() {
    assert_eq!(Part::NAMESPACE, "outline.parts");
    assert_eq!(Part::ROLES, [(1, "Heading"), (2, "Paragraph")]);
    assert_eq!(Part::Paragraph.tag(), 2);
    assert_eq!(Part::from_tag(2), Some(Part::Paragraph));
    assert_eq!(Part::from_tag(3), None);
}
