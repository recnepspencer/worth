use worth_query_host::{DisplayFrames, Offer};
fn twice<P>(d: &mut DisplayFrames<P>, offer: Offer<P>) {
    let _ = d.accept(offer);
    let _ = d.accept(offer);
}
fn main() {}
