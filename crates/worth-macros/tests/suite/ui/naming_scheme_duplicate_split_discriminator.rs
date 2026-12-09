#[derive(worth_macros::WorthNamingScheme)]
#[worth(scheme = "acme.faces", entity = Face, role = FaceRole, split(Side = Ordinal, Side = Position))]
pub struct FaceNames;

fn main() {}
