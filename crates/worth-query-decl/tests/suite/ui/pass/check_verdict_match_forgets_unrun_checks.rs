use worth_query_decl::lowering::CheckVerdict;

fn blocks_release(verdict: CheckVerdict) -> bool {
    match verdict {
        CheckVerdict::Pass | CheckVerdict::NotApplicable => false,
        CheckVerdict::Fail | CheckVerdict::Undecided | CheckVerdict::NotRun | CheckVerdict::Stopped => true,
    }
}

fn main() {
    blocks_release(CheckVerdict::NotRun);
}
