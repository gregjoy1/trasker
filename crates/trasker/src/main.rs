//! The client: the command line, the listener and the client configuration.

use std::io::{self, Write};

fn main() -> io::Result<()> {
    writeln!(io::stdout(), "trasker {}", env!("CARGO_PKG_VERSION"))
}
