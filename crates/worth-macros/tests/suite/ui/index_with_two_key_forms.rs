#[derive(worth_macros::WorthIndex)]
#[worth(name = "acme.by_window", on = Booking, ordered(start), interval(start, end))]
pub struct ByWindow;

fn main() {}
