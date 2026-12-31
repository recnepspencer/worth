use worth_query_host::{Accepted, DisplayFrame, Error, DisplayFrames, Shown};

fn turn<P, B>(display: &mut DisplayFrames<P>, screen: &mut Option<B>, gesture: bool,
    read: impl FnOnce(&Shown<P>) -> Result<B, Error>) -> Result<(), Error> {
    let offer = match display.poll()? {
        DisplayFrame::Quiet | DisplayFrame::Pending { .. } => return Ok(()),
        DisplayFrame::Withdrawn => { *screen = None; return Ok(()); }
        DisplayFrame::Offered(offer) => offer,
    };
    if gesture { return Ok(()); }
    let bundle = match read(offer.shown()) {
        Ok(next) => next,
        Err(e) => {
            if display.withdrawn()? { *screen = None; }
            return Err(e);
        }
    };
    match display.accept(offer)? {
        Accepted::Shown => *screen = Some(bundle),
        Accepted::Superseded => (),
        Accepted::Withdrawn => *screen = None,
    }
    Ok(())
}
fn main() {}
