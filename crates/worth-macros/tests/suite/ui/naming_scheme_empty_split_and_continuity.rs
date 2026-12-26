#[derive(worth_macros::WorthNamingScheme)]
#[worth(scheme = "acme.faces", entity = Face, role = FaceRole, split())]
pub struct FaceNames;

#[derive(worth_macros::WorthNamingScheme)]
#[worth(scheme = "acme.shells", entity = Shell, role = ShellRole, continuity())]
pub struct ShellNames;

fn main() {}
