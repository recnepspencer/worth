use super::*;

pub(in super::super) fn enroll(home: &Home<Desk>) -> People {
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut who = Vec::new();
    for name in ["clerk", "ana", "bot", "robot", "reader"] {
        let principal = home
            .govern(|tx| tx.set_principal(name.as_bytes(), true))
            .map(|(answer, _)| answer)
            .expect("a principal");
        let main = format!("{name}@main");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(main.as_bytes()),
                principal,
                branch,
                GrantTarget::Branch(MAIN),
            ))
        })
        .map(|_| ())
        .expect("a branch grant");
        who.push(principal);
    }
    let scope = GrantTarget::Scope(SCOPE);
    let [clerk, ana, bot, robot, reader] = who[..] else {
        panic!("five principals");
    };
    // The importer only enters and reads `MAIN`, the reviewer also
    // approves merges into it and the lead merges and deletes; none of
    // them writes it.
    let (enter, read) = (Ability::Enter, Ability::Read);
    let staff = [
        ("importer", Rights::of(&[enter, read])),
        ("rev", Rights::of(&[enter, read, Ability::Approve])),
        (
            "lead",
            Rights::of(&[enter, read, Ability::Merge, Ability::Delete]),
        ),
    ];
    let staff = staff.map(|(name, on_main)| {
        let principal = home
            .govern(|tx| tx.set_principal(name.as_bytes(), true))
            .map(|(answer, _)| answer)
            .expect("a principal");
        let main = format!("{name}@main");
        let target = GrantTarget::Branch(MAIN);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(main.as_bytes()),
                principal,
                on_main,
                target,
            ))
        })
        .map(|_| ())
        .expect("a branch grant");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(name.as_bytes()),
                principal,
                rows,
                scope,
            ))
        })
        .map(|_| ())
        .expect("a grant");
        principal
    });
    let [importer, rev, lead] = staff;
    home.govern(|tx| {
        tx.grant(&Grant::allow(worth_query_host::grant_named(b"ana"), ana, rows, scope).delegable())
    })
    .map(|_| ())
    .expect("a grant");
    for (label, who) in [(&b"robot"[..], robot), (b"clerk", clerk)] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label),
                who,
                rows,
                scope,
            ))
        })
        .map(|_| ())
        .expect("a grant");
    }
    // The bot's own rights on the scope: a job it runs on Ana's
    // delegation still stands or falls with that delegation alone.
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"bot"),
            bot,
            rows,
            scope,
        ))
    })
    .map(|_| ())
    .expect("a grant");
    let reads = Rights::of(&[Ability::Read]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"reader"),
            reader,
            reads,
            scope,
        ))
    })
    .map(|_| ())
    .expect("a grant");
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(worth_query_host::grant_named(b"bot<-ana"), bot, rows, scope)
                .delegated_from(worth_query_host::grant_named(b"ana")),
        )
    })
    .map(|_| ())
    .expect("a delegation");
    People {
        clerk,
        ana,
        bot,
        robot,
        reader,
        importer,
        rev,
        lead,
    }
}
