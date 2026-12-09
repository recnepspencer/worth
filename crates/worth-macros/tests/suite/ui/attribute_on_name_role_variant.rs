#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthNameRole)]
#[worth(namespace = "outline.parts")]
#[repr(u16)]
pub enum Part {
    Heading = 1,
    #[worth(rename = "para")]
    Paragraph = 2,
}

fn main() {}
