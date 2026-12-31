use worth_query_decl::lowering::WorthAnswer;
use worth_query_host::CaseOutput;
use worth_query_ops::{HomeConfig, Supplying};

fn tamper_supplying<A: WorthAnswer>(open: &mut Supplying<A>) {
    let _ = &open.row;
    let _ = &mut open.asking;
    open.parts.clear();
    let _ = &open.work;
}

fn forge_case_output<'r>(row: u64, existing: CaseOutput<'r, u64>) -> CaseOutput<'r, u64> {
    let _ = existing.into_row();
    CaseOutput::from_confined(row)
}

fn leak_cursor_secret(config: &HomeConfig) -> &[u8; 32] {
    config.cursor_secret()
}

fn main() {}
