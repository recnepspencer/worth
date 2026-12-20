from worth_app_guard.cases import Case


def action(writes, count):
    return Case(writes, {"src/lib.rs": f'#[derive(WorthAction)] #[worth(action = "shop.act", writes({writes}))] struct Act {{}}'},
                advisories=count)


CASES = [
    action("A, B, C, D, E, F, G, H", 1),
    action("A::X, B, C, D, E, F, G, H, I", 1),
    action("A, B, C", 0),
    action("A::X, A::Y, B, C, D, E, F, G", 0),
]
