#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.part")]
pub struct Part {
    #[worth(index())]
    pub code: u64,
}

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.zone")]
pub struct Zone {
    #[worth(index(spatial, levels = 4, levels = 8))]
    pub area: u64,
}

fn main() {}
