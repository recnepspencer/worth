#[derive(worth_macros::WorthManagedIndex)]
#[worth(index = "acme.by_window", on = Booking, ordered(start), interval(start, end))]
pub struct ByWindow;

fn main() {}
