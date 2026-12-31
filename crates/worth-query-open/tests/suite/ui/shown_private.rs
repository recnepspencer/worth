use worth_query_host::Shown;
fn forge<P>(prior: Shown<P>, other: Shown<P>) -> Shown<P> {
    Shown { head: *other.head(), ..prior }
}
fn main() {}
