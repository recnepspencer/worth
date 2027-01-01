use worth_query_decl::{BoundedString, advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, WorthEntity};
use worth_query_decl::lowering::{WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthEntity};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "acme.face_roles")]
#[repr(u16)]
pub enum FaceRole {
    Side = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "acme.edge_roles")]
#[repr(u16)]
pub enum EdgeRole {
    Seam = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "acme.edge_ordinal", role = EdgeRole)]
pub struct EdgeOrdinal {
    pub index: u32,
}

#[derive(WorthEntity)]
#[worth(name = "acme.face")]
pub struct Face {
    pub label: BoundedString<16>,
}

#[derive(WorthNamingScheme)]
#[worth(name = "acme.faces", entity = Face, role = FaceRole, split(Side = EdgeOrdinal))]
pub struct FaceNames;

fn main() {}
