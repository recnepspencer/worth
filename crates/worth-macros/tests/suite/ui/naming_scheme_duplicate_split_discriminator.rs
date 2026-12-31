#[derive(worth_macros::WorthNamingScheme)]
#[worth(name = "acme.faces", entity = Face, role = FaceRole, split(Side = Ordinal, Side = Position))]
pub struct FaceNames;

fn main() {}
