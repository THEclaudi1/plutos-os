//! Native-messaging host for the Pikko Firefox add-on. The browser starts it
//! and talks to it over stdin and stdout; it talks to agentd's socket.

use std::io::{stdin, stdout};
use std::path::PathBuf;

fn main() {
    let socket = std::env::var_os("PIKKO_SOCKET")
        .map(PathBuf::from)
        .or_else(|| pikko_agent::paths::default_socket().ok());
    let agent = pikko_browser_host::SocketAgent::new(socket);
    let mut input = stdin().lock();
    let mut output = stdout().lock();
    // Ends quietly when the browser closes the pipe.
    let _ = pikko_browser_host::run(&mut input, &mut output, &agent);
}
