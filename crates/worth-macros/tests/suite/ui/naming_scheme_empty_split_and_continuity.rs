#[derive(worth_macros::WorthNamingScheme)]
#[worth(name = "acme.faces", entity = Face, role = FaceRole, split())]
pub struct FaceNames;

#[derive(worth_macros::WorthNamingScheme)]
#[worth(name = "acme.shells", entity = Shell, role = ShellRole, continuity())]
pub struct ShellNames;

fn main() {}
