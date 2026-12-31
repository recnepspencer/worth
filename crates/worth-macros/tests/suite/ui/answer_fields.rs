use worth_macros::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "bank.missing", answers = Price)]
struct Missing {
    lot: EntityRef<Lot>,
    #[worth(answer)] amount: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.raw", answers = Price)]
struct Raw {
    lot: EntityRef<Lot>,
    #[worth(evidence)] asked: [u8; 32],
    #[worth(answer)] amount: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.global", scope = home, answers = Price)]
struct Global {
    lot: EntityRef<Lot>,
    #[worth(evidence)] asked: EvidenceRef<Price>,
    #[worth(answer)] amount: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.extra", answers = Price)]
struct Extra {
    lot: EntityRef<Lot>,
    #[worth(evidence)] asked: EvidenceRef<Price>,
    #[worth(answer)] amount: Option<u64>,
    input: u64,
}

fn main() {}
