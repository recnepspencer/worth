from worth_app_guard.cases import Case

CASES = [
    Case("qualified Weak home beside a snapshot, in a multiline generic struct", {"src/lib.rs": (
        "use std::sync::Weak;\n"
        "pub struct Desk<P>\nwhere\n    P: Program,\n{\n"
        "    home: Weak<\n        worth_query_host::Home<P>,\n    >,\n"
        "    pinned: worth_query_host::PinnedSnapshot<P>,\n}\n")}, errors=1),
    Case("aliased shared home beside a session, braced and tuple", {
        "src/types.rs": "pub type SharedHome = std::sync::Arc<std::sync::Mutex<Home<App>>>;\n"
                        "use worth_query_host::Session as Seat;\n",
        "src/lib.rs": ("mod types;\nuse types::{SharedHome, Seat};\n"
                       "struct Front { home: SharedHome, seat: Seat<App> }\n"
                       "struct Pair(Arc<Home<App>>, Session<App>);\n"),
    }, errors=2),
    Case("Deref to a pinned snapshot or a session", {"src/lib.rs": (
        "impl<P> std::ops::Deref for View<P> {\n    type Target = PinnedSnapshot<P>;\n"
        "    fn deref(&self) -> &Self::Target { &self.0 }\n}\n"
        "impl Deref for Seat { type Target = worth_query_host::Session<App>; fn deref(&self) -> &Session<App> { &self.0 } }\n")},
        errors=2),
    Case("the composition root may wire homes to sessions", {
        "src/app/root.rs": ("struct Root { home: Arc<Home<App>>, session: Session<App> }\n"
                            "impl Deref for Root { type Target = Session<App>; fn deref(&self) -> &Session<App> { &self.session } }\n"),
        "src/lib.rs": "mod app;\n",
    }, manifest={"composition_root": "src/app"}),
    Case("a home alone, a session alone, a HomeId, and comments", {"src/lib.rs": (
        "struct Keeper { home: Arc<Home<App>> }\n"
        "struct Seat { session: Session<App>, id: Arc<HomeId> }\n"
        "struct Pins { home_id: HomeId, pinned: PinnedSnapshot<App> }\n"
        "// struct Shadow { home: Arc<Home<App>>, session: Session<App> }\n"
        "impl Deref for Wrapper { type Target = Vec<u8>; fn deref(&self) -> &Vec<u8> { &self.0 } }\n")}),
    Case("renamed Arc and Weak still share the home", {"src/lib.rs": (
        "use std::sync::Arc as Shared;\nuse std::sync::Weak as W;\n"
        "struct Front<P> { home: Shared<Home<P>>, session: Session<P> }\n"
        "struct Back<P> { home: W<worth_query_host::Home<P>>, pinned: PinnedSnapshot<P> }\n")}, errors=2),
    Case("a rename of Arc in another module does not reach this one", {"src/lib.rs": (
        "mod a { use std::sync::Arc as Shared; }\n"
        "mod b { struct Shared<T>(T); struct Front<P> { home: Shared<Home<P>>, session: Session<P> } }\n")}),
    Case("renames in a grouped use reach the whole file", {"src/lib.rs": (
        "use std::sync::{Arc as Shared, Weak as W};\n"
        "struct Front<P> { home: Shared<Home<P>>, session: Session<P> }\n"
        "struct Back<P> { home: W<Home<P>>, pinned: PinnedSnapshot<P> }\n")}, errors=2),
    Case("Arc renamed through a grouped self shares the home", {"src/lib.rs": (
        "use std::sync::Arc::{self as r#Shared};\n"
        "struct Front<P> { home: Shared<Home<P>>, session: Session<P> }\n")}, errors=1),
    Case("a grouped use inside one module stays in that module", {"src/lib.rs": (
        "mod a { use std::sync::{Arc as Shared}; }\n"
        "mod b { struct Shared<T>(T); struct Front<P> { home: Shared<Home<P>>, session: Session<P> } }\n")}),
]
