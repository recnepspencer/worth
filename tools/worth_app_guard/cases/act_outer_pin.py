from worth_app_guard.cases import Case

CASES = [
    Case(
        "outer pin read inside .act closure",
        {
            "src/lib.rs": """
                pub fn close(s: &Session<App>) -> Result<(), Error> {
                    let pin = s.pin()?;
                    s.act(Run::fresh(id, Close), |d, _| {
                        if pin.check::<Risk>(book)? != CheckVerdict::Pass {
                            return Err(blocked());
                        }
                        d.set(id, Period::STATE, Closed)
                    })?;
                    Ok(())
                }
            """
        },
        advisories=1,
    ),
    Case(
        "outer pin passed inside .try_act closure",
        {
            "src/lib.rs": """
                pub fn update(s: &Session<App>) -> Result<(), Error> {
                    let pin = s.pin()?;
                    s.try_act::<_, _, Error>(Run::fresh(id, Update), |d, _| {
                        let _ = helper(&pin)?;
                        d.set(id, Item::SCORE, 1)?;
                        Ok(())
                    })?;
                    Ok(())
                }
            """
        },
        advisories=1,
    ),
    Case(
        "outer pin read inside .act_checked closure",
        {
            "src/lib.rs": """
                pub fn verify(s: &Session<App>) -> Result<(), Error> {
                    let pin = s.pin()?;
                    s.act_checked(Run::fresh(id, Verify), |d, _| {
                        let _ = pin.row(id)?;
                        d.set(id, Item::SCORE, 1)
                    })?;
                    Ok(())
                }
            """
        },
        advisories=1,
    ),
    Case(
        "reads through draft and read_answer inside .act closure",
        {
            "src/lib.rs": """
                pub fn close(s: &Session<App>) -> Result<(), Error> {
                    s.act(Run::fresh(id, Close), |d, input| {
                        let p = d.row(id)?;
                        d.read_answer(input.signoff)?;
                        d.set(id, Period::STATE, Closed)
                    })?;
                    Ok(())
                }
            """
        },
    ),
    Case(
        "pin outside .act closure and method .pin() are clean",
        {
            "src/lib.rs": """
                pub fn read_then_act(s: &Session<App>) -> Result<(), Error> {
                    let pin = s.pin()?;
                    let _ = pin.row(id)?;
                    s.act(Run::fresh(id, Close), |d, _| {
                        d.set(id, Period::STATE, Closed)
                    })?;
                    Ok(())
                }
            """
        },
    ),
]
