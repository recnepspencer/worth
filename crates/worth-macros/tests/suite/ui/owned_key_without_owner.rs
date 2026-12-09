#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.line", key = position)]
pub struct Line {
    pub position: u32,
}

fn main() {}
