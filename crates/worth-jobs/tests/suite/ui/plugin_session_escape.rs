//! A plugin session is its plugin's principal reading and acting for its
//! purpose: it hands out no governance, home storage, raw home or the
//! session it wraps.
use worth_jobs::PluginSession;

fn escape<P>(session: &PluginSession<P>, who: worth_query_decl::EntityId) {
    let _ = session.set_member(who, who, true);
    let _ = session.reclaim_pages();
    let _ = session.home();
    let _ = &session.session;
}

fn main() {
    let _ = escape::<()>;
}
