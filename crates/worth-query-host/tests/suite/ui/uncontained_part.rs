mod parts;
use parts::{App, Assembly, Model};
use worth_query_decl::worth_part;
use worth_query_host::Home;

worth_part! { pub struct Other; }

fn unlisted(home: &Home<App>) {
    let _ = home.part::<Other>();
    let _ = home.part::<Model>().part::<Assembly>();
    let _ = home.part::<Model>().part::<App>();
}

// Even generic, hand-written scopes must go through Contains. A function
// accepting any borrow can otherwise coerce to one accepting a static borrow.
struct Scope<T>(T);

fn coerce(home: Home<Scope<fn(&u8)>>) -> Home<Scope<fn(&'static u8)>> {
    home
}

fn main() {}
