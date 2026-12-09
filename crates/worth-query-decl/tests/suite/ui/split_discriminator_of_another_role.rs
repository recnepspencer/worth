use worth_query_decl::{BoundedString, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthSchema};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "acme.face_roles")]
#[repr(u16)]
pub enum FaceRole {
    Side = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "acme.edge_roles")]
#[repr(u16)]
pub enum EdgeRole {
    Seam = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "acme.edge_ordinal", role = EdgeRole)]
pub struct EdgeOrdinal {
    pub index: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.face")]
pub struct Face {
    pub label: BoundedString<16>,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "acme.faces", entity = Face, role = FaceRole, split(Side = EdgeOrdinal))]
pub struct FaceNames;

fn main() {}
