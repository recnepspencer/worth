use worth_query_host::{DisplayFrames, Offer};
fn manual<P>(d: &mut DisplayFrames<P>, offer: Offer<P>) {
    let _ = d.accept(offer, None);
}
fn main() {}
