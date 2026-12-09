//! `ftll-link-echo`: accepts one link on stdin and stdout and runs the echo peer on it, as
//! `ftll satellite --stdio` will run a satellite. Used by the stdio transport tests.

#[path = "echo.rs"]
mod echo;

use ftll_link::transport::stdio;
use ftll_link::{Link, LinkConfig, Trusted};
use ftll_protocol::link::Role;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let config = LinkConfig::new(Role::Satellite, "echo");
    let accepted = Link::accept(stdio::current(), config, &Trusted::roles([Role::Commander])).await;
    match accepted {
        Ok((_link, incoming, _)) => echo::serve(incoming, None).await,
        Err(error) => {
            eprintln!("ftll-link-echo: {error}");
            std::process::exit(2);
        }
    }
}
