use super::*;

/// The desk's row of `quote`, filed once under everything it says.
pub(in super::super) fn quoted(session: &Session<Desk>, quote: Quote) -> Test<EntityRef<Quote>> {
    let refs = [quote.first, quote.second].map(|file| file.map(|file| file.id()));
    let named = (
        quote.number,
        quote.sealed.map(|file| file.id()),
        quote.until,
    );
    let key = format!("{named:?}{refs:?}{:?}", quote.wanted.tiles);
    let row = EntityRef::keyed(SCOPE, key.as_bytes());
    if session.pin()?.exists(row)? {
        return Ok(row);
    }
    let mut quote = Some(quote);
    let acted = session.try_act::<Edit, _, Error>(Run::Fresh, session.principal(), None, |d| {
        let quote = quote.take().ok_or(Error::InvalidConfig)?;
        Ok(d.in_scope(SCOPE).insert_keyed(key.as_bytes(), quote)?)
    })?;
    Ok(acted.executed()?.0)
}

/// A kind asked about a quote.
pub trait Asks: WorthJob {
    /// Asks its question about `quote` as `session` and dispatches it.
    fn ask(
        jobs: &JobHost<Desk>,
        session: &Session<Desk>,
        quote: EntityRef<Quote>,
        options: JobOptions,
    ) -> Result<(EntityRef<Self::Answer>, JobId), Error>;
}

macro_rules! asks {
    ($($kind:ty),*) => {$(
        impl Asks for $kind {
            fn ask(
        jobs: &JobHost<Desk>,
                session: &Session<Desk>,
                quote: EntityRef<Quote>,
                options: JobOptions,
            ) -> Result<(EntityRef<Self::Answer>, JobId), Error> {
                let acted =
                    session.try_act::<Request, _, Error>(Run::Fresh, quote.id(), None, |d| {
                        let asked = d.ask::<<$kind as WorthJob>::Answer>(quote)?;
                        Ok((asked.row(), jobs.dispatch::<$kind>(d, &asked, options)?))
                    })?;
                Ok(acted.executed()?.0)
            }
        }
    )*};
}

asks!(
    Render,
    Unlimited,
    Proof,
    Extract,
    Import,
    Single,
    Solve,
    ImportField,
    Export,
    Archive
);

/// The page count of every rendering that came back to `session`'s branch,
/// whether or not the question it answered still stands.
pub(in super::super) fn rendered(session: &Session<Desk>) -> Test<Vec<u32>> {
    let pin = session.pin()?;
    let mut pages = Vec::new();
    for row in pin.query_all(Renderings)? {
        match pin.standing(row.id()?)? {
            Some(Standing::Current(found)) => pages.push(*found.value()),
            Some(Standing::Retired(found)) => pages.extend(found.historical().copied()),
            Some(Standing::Open | Standing::Expired { .. }) | None => {}
        }
    }
    pages.sort_unstable();
    Ok(pages)
}

/// Ana and the robot hold rights on the scope's rows; the bot holds them
/// only through Ana's delegable grant. Each also holds `MAIN` itself, to
/// enter it, commit to it and keep job records there.
pub(in super::super) fn enroll(home: &Home<Desk>) -> Test<People> {
    let g = home.governance();
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut enrolled = Vec::new();
    for name in ["ana", "bot", "robot", "reader"] {
        let who = g.register_principal(name.as_bytes())?;
        let main = format!("{name}@main");
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            who,
            branch,
            GrantTarget::Branch(MAIN),
        ))?;
        enrolled.push(who);
    }
    let [ana, bot, robot, reader] = enrolled[..] else {
        return Err("four principals".into());
    };
    let scope = GrantTarget::Scope(SCOPE);
    g.grant(&Grant::allow(g.grant_id(b"ana"), ana, rows, scope).delegable())?;
    g.grant(&Grant::allow(g.grant_id(b"robot"), robot, rows, scope))?;
    let reads = Rights::of(&[Ability::Read]);
    g.grant(&Grant::allow(g.grant_id(b"reader"), reader, reads, scope))?;
    g.grant(
        &Grant::allow(g.grant_id(b"bot<-ana"), bot, rows, scope).delegated_from(g.grant_id(b"ana")),
    )?;
    Ok(People {
        ana,
        bot,
        robot,
        reader,
    })
}
