use worth_query_host::{LiveDisplay, Offer};
fn manual<P>(d: &mut LiveDisplay<P>, offer: Offer<P>) {
    let _ = d.accept(offer, None);
}
fn main() {}
