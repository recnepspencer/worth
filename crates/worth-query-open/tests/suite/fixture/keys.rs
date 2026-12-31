#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "fixture.text_key", version = 1, life = owner)]
pub struct TextKey(pub worth_query_decl::BoundedString<64>);

impl TextKey {
    pub fn new(value: &str) -> Self {
        Self(worth_query_decl::BoundedString::new(value).expect("text key fits"))
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name ="fixture.ordinal",version=1,life=owner)]
pub struct Ordinal(pub i64);
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name ="fixture.plankey",version=1,life=owner)]
pub struct PlanKey {
    pub group: u64,
    pub index: u64,
}

impl PlanKey {
    pub fn number(index: u64) -> Self {
        Self { group: 0, index }
    }
    /// Test plans use short, case-sensitive identifiers. Assign an ordinal
    /// to each word of the grammar, including its length.
    pub fn word(word: &str) -> Self {
        let ordinal = word.chars().fold(1u128, |prefix, c| {
            assert!(c.is_ascii_graphic());
            prefix
                .checked_mul(96)
                .unwrap()
                .checked_add(u128::from(u32::from(c) - 32))
                .unwrap()
        });
        Self {
            group: u64::try_from(ordinal >> 64).unwrap() + 1,
            index: u64::try_from(ordinal & u128::from(u64::MAX)).unwrap(),
        }
    }
}
