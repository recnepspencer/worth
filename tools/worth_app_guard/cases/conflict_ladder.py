from worth_app_guard.cases import Case


def case(name, code, errors=0):
    return Case(name, {"src/lib.rs": code}, errors=errors)


CASES = [
    case("typed", 'fn f(c: &FieldConflict) { c.row == Task::ROW_NAME && c.field != "due" }', 2),
    case("reverse", 'for x in r.field_conflicts() { if "cost" == x.field || ROW_NAME != x.row {} }', 2),
    case("alias", 'use worth_query_host::FieldConflict as FC; fn f(item: FC) { item.row == r#"task"# }', 1),
    case("iterator", 'r.field_conflicts().iter().find(|c| c.field == "code");', 1),
    case("local collection", 'let rows = r.field_conflicts(); for c in rows { c.field == "code" }', 1),
    case("local iterator", 'let rows = r.field_conflicts(); rows.iter().any(|x| x.row == ROW_NAME);', 1),
    case("if let", 'if let Some(c) = review.field_conflicts().first() { c.field == "due" }', 1),
    case("slice", 'let [c] = review.field_conflicts() else { return }; c.row == Task::ROW_NAME;', 1),
    case("direct", 'r.field_conflicts()[0].row == Task::ROW_NAME;', 1),
    case("other scope", 'fn f(c: &FieldConflict) {} fn g(c: Change) { c.row == ROW_NAME }'),
    case("selection", 'let x = &r.field_conflicts()[0]; x.row /* old */ == Task::ROW_NAME;', 1),
    case("legacy chooser", "choices.choose_field (id, Task::DUE, side);", 1),
    case("typed dispatch", "for x in r.field_conflicts() { x.is(Task::DUE); r.choose(&mut res, x, s); }"),
    case("unrelated", 'fn f(c: Change) { c.row == Task::ROW_NAME && c.field == "due" }'),
    case("display", 'fn f(c: &FieldConflict) { label(c.field); c.kind == kind }'),
    case("ignored", '// choose_field()\nconst S: &str = "choose_field()"; #[cfg(test)] fn f(){choose_field()}'),
]
