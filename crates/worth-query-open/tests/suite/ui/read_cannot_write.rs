use worth_query_host::{read, Answer, Reads};

#[read(name = "shop.insert")]
pub fn insert(r: &Reads) -> Answer<()> {
    r.insert(())
}

fn main() {}
