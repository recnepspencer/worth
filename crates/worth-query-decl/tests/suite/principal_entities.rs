//! A program names at most one principal entity, `#[worth(entity = "..",
//! principal)]`: the table its home mints principals in. Assembly admits
//! it only as a branch row placed on its own, so a principal's row is
//! placed under exactly the id the home registered it as.

use worth_query_decl::{
    BoundedString, EntityRef, Error, ProgramDecl, ProgramParts, WorthEntity, WorthPrincipal,
    WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "staff.person", principal)]
pub struct Person {
    pub name: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.robot", principal)]
pub struct Robot {
    pub serial: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.desk")]
pub struct Desk {
    pub floor: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.seat", principal, owned_by = Desk)]
pub struct Seat {
    pub row: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.login", principal, scope = home)]
pub struct Login {
    pub handle: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.badge", principal, disclosed_with = Desk, via = desk)]
pub struct Badge {
    pub desk: EntityRef<Desk>,
}

#[derive(WorthSchema)]
#[worth(entity = "staff.locker", disclosed_with = Person, via = owner)]
pub struct Locker {
    pub owner: EntityRef<Person>,
}

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match ProgramDecl::assemble("staff.program", 1, parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

fn principal_of<P: WorthPrincipal>() -> &'static str {
    P::ENTITY.name()
}

#[test]
fn the_one_principal_entity_names_the_table_principals_are_minted_in() {
    const PEOPLE: ProgramParts = ProgramParts {
        entities: &[Person::ENTITY, Desk::ENTITY],
        ..ProgramParts::EMPTY
    };
    let program = ProgramDecl::assemble("staff.program", 1, &PEOPLE).unwrap();
    let principal = program.principal().expect("a principal entity");
    assert_eq!(principal.table(), Person::ENTITY.table());
    assert_eq!(principal_of::<Person>(), "staff.person");
    assert!(!Desk::ENTITY.is_principal());
    const NONE: ProgramParts = ProgramParts {
        entities: &[Desk::ENTITY],
        ..ProgramParts::EMPTY
    };
    let program = ProgramDecl::assemble("staff.program", 1, &NONE).unwrap();
    assert!(program.principal().is_none());
}

#[test]
fn a_second_principal_entity_is_refused() {
    const TWO: ProgramParts = ProgramParts {
        entities: &[Person::ENTITY, Robot::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&TWO, "staff.robot", "at most one principal entity");
}

#[test]
fn a_principal_entity_is_a_branch_row_placed_on_its_own() {
    const OWNED: ProgramParts = ProgramParts {
        entities: &[Desk::ENTITY, Seat::ENTITY],
        ..ProgramParts::EMPTY
    };
    const HOMED: ProgramParts = ProgramParts {
        entities: &[Login::ENTITY],
        ..ProgramParts::EMPTY
    };
    const CHILD: ProgramParts = ProgramParts {
        entities: &[Desk::ENTITY, Badge::ENTITY],
        ..ProgramParts::EMPTY
    };
    const OWNER: ProgramParts = ProgramParts {
        entities: &[Person::ENTITY, Locker::ENTITY],
        ..ProgramParts::EMPTY
    };
    let reason = "a principal entity is a branch row of its own";
    refused_as(&OWNED, "staff.seat", reason);
    refused_as(&HOMED, "staff.login", reason);
    refused_as(&CHILD, "staff.badge", reason);
    refused_as(&OWNER, "staff.person", reason);
}
