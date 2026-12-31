#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.line", key = position)]
pub struct Line {
    pub position: u32,
}

fn main() {}
