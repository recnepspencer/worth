//! Handwritten declarations pass through the same shape and class checks,
//! and a floor's group owner is the program's own declaration of it.
use worth_query_decl::lowering::{RuleDecl, WorthEntity};
use worth_query_decl::{
    lowering::ProgramParts, lowering::ReductionDecl, Counter, EntityRef, ProgramDecl, WorthEntity,
    WorthGroup, WorthReduction,
};

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name="bank.entry",disclosed_with=Account,via=account)]
pub struct Entry {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub amount: i64,
    #[worth(weak_ref = "previous account assignment")]
    pub alternate: EntityRef<Account>,
    pub narrow: i32,
    pub missing: Option<i64>,
    #[worth(sensitive)]
    pub private: i64,
    pub count: Counter,
    #[worth(derived = "amount + pocket")]
    pub formula: i64,
}

#[derive(WorthGroup)]
#[worth(name="bank.pockets",groups(Entry by (Entry::POCKET)))]
pub struct Pockets;

#[derive(WorthReduction)]
#[worth(name="bank.total",group=Pockets,leaf(Entry::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct Total;

#[derive(WorthReduction)]
#[worth(name="bank.private",group=Pockets,leaf(Entry::PRIVATE),summary=worth_query_decl::ExactSum<i64>)]
pub struct Private;

fn assemble(
    reductions: &'static [ReductionDecl],
    rules: &'static [RuleDecl],
) -> Result<ProgramDecl, worth_query_decl::Error> {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .reductions(reductions)
        .rules(rules);
    ProgramDecl::assemble("bank", 1, &parts)
}

const TOTAL: ReductionDecl = ReductionDecl::of::<Total>();
#[test]
fn floor_requires_its_declared_reduction() {
    const FLOOR: &[RuleDecl] = &[RuleDecl::nonnegative::<Total>("bank.floor")];
    assemble(&[TOTAL], FLOOR).unwrap();
    assert!(assemble(&[], FLOOR).is_err());
}
#[test]
fn protected_scalar_is_valid_but_foreign_optional_and_derived_inputs_are_not() {
    const VALID: &[ReductionDecl] = &[TOTAL, ReductionDecl::of::<Private>()];
    assemble(VALID, &[]).unwrap();
    const INVALID: &[ReductionDecl] = &{
        let mut cases = [TOTAL; 6];
        cases[0].via = 3;
        cases[1].keys = &[6];
        cases[2].leaf = &[5];
        cases[3].leaf = &[7];
        cases[4].leaf = &[8];
        cases[5].leaf = &[99];
        cases
    };
    for bad in INVALID {
        assert!(assemble(std::slice::from_ref(bad), &[]).is_err(), "{bad:?}");
    }
}

#[test]
fn floor_cannot_disclose_the_sign_of_a_private_sum() {
    const SUM: &[ReductionDecl] = &[ReductionDecl::of::<Private>()];
    assemble(SUM, &[]).unwrap();
    const FLOOR: &[RuleDecl] = &[RuleDecl::nonnegative::<Private>("bank.floor")];
    assert!(assemble(SUM, FLOOR).is_err());
}

mod membership {
    use super::*;
    use worth_query_decl::lowering::{Value, WorthAbilities, WorthProducer, WorthSubject};
    use worth_query_decl::{
        lowering::ComponentDecl, lowering::ComponentJoin, lowering::GroupDecl, EntityId, Error,
        SecretField, WorthAbilities, WorthProducer,
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(name = "bank.permissions")]
    enum Permissions {
        Audit,
    }

    #[derive(WorthEntity)]
    #[worth(name = "bank.node", disclosed_with = Account)]
    struct Node {
        account: EntityRef<Account>,
        active: bool,
        #[worth(sensitive)]
        private: bool,
        #[worth(capability = Permissions::Audit)]
        restricted: bool,
        secret: SecretField<bool>,
    }

    #[derive(WorthEntity)]
    #[worth(name = "bank.link", disclosed_with = Account)]
    struct Link {
        account: EntityRef<Account>,
        #[worth(weak_ref = "left end")]
        left: EntityRef<Node>,
        #[worth(weak_ref = "right end")]
        right: EntityRef<Node>,
        active: bool,
        #[worth(sensitive, weak_ref = "hidden end")]
        private: EntityRef<Node>,
        #[worth(capability = Permissions::Audit, weak_ref = "restricted end")]
        restricted: EntityRef<Node>,
        secret: SecretField<bool>,
    }

    // A handwritten subject can supply positions the typed derives would refuse.
    macro_rules! assemble_subject {
        ($fields:expr, $components:expr) => {{
            struct Subject;
            impl WorthSubject for Subject {
                type Input = Node;
                type Ref = EntityId;
                const GROUP: Option<GroupDecl> = Some(GroupDecl {
                    name: "bank.members",
                    owner: Account::ENTITY,
                    fields: $fields,
                    components: $components,
                });
                fn bind(owner: EntityId, _: &[Value]) -> Result<EntityId, Error> {
                    Ok(owner)
                }
            }
            #[derive(WorthProducer)]
            #[worth(name = "bank.size", subject = Subject, output = u64)]
            struct Size;
            let parts = ProgramParts::new()
                .entities(&[Account::ENTITY, Node::ENTITY, Link::ENTITY])
                .abilities(&[Permissions::ABILITIES])
                .producers(&[Size::PRODUCER]);
            ProgramDecl::assemble("bank", 1, &parts)
        }};
    }
    macro_rules! components {
        ($flag:expr, $from:expr, $to:expr, $active:expr) => {
            assemble_subject!(
                &[],
                Some(ComponentDecl {
                    prescribed: Some($flag),
                    joins: &[ComponentJoin::Link {
                        row: Link::ENTITY,
                        from: $from,
                        to: $to,
                        participates: Some($active),
                    }],
                })
            )
        };
    }

    #[test]
    fn managed_addresses_require_open_keys_mobility_and_incidence() {
        const A: u16 = Link::LEFT.position();
        const B: u16 = Link::RIGHT.position();
        const ON: u16 = Link::ACTIVE.position();
        const FLAG: u16 = Node::ACTIVE.position();
        assemble_subject!(&[FLAG], None).unwrap();
        components!(FLAG, A, B, ON).unwrap();
        macro_rules! reject {
            ($field:ident) => {{
                const N: u16 = Node::$field.position();
                const L: u16 = Link::$field.position();
                let results = [
                    assemble_subject!(&[N], None),
                    components!(N, A, B, ON),
                    components!(FLAG, L, B, ON),
                    components!(FLAG, A, L, ON),
                    components!(FLAG, A, B, L),
                ]
                .map(|result| result.map(drop));
                assert!(results.iter().all(Result::is_err), "{results:?}");
            }};
        }
        reject!(PRIVATE);
        reject!(RESTRICTED);
        reject!(SECRET);
    }
}
