#[derive(worth_macros::WorthNamingScheme)]
#[worth(scheme = "acme.faces", entity = Face, role = FaceRole, split(Side = Ordinal, r#Side = Position))]
pub struct FaceNames;

fn main() {}
