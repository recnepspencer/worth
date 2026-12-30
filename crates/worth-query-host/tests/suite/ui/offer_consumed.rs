use worth_query_host::{LiveDisplay, Offer};
fn twice<P>(d: &mut LiveDisplay<P>, offer: Offer<P>) {
    let _ = d.accept(offer);
    let _ = d.accept(offer);
}
fn main() {}
