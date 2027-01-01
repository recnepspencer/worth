use worth_query_decl::lowering::WorthAnswer;
use worth_query_ops::{HomeConfig, Supplying};

fn tamper_supplying<A: WorthAnswer>(open: &mut Supplying<A>) {
    let _ = &open.row;
    let _ = &mut open.asking;
    open.parts.clear();
    let _ = &open.work;
}

fn leak_cursor_secret(config: &HomeConfig) -> &[u8; 32] {
    config.cursor_secret()
}

fn main() {}
