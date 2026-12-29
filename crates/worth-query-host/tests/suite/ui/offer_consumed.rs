use worth_query_host::{LiveDisplay, Offer};
fn twice<P>(d: &mut LiveDisplay<P>, offer: Offer<P>) {
    let _ = d.accept(offer, None);
    let _ = d.accept(offer, None);
}
fn main() {}
