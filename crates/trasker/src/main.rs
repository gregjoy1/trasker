//! The `trasker` binary: the command line, the listener and the configuration.

use std::io::{self, Write};

fn main() -> io::Result<()> {
    writeln!(io::stdout(), "trasker {}", env!("CARGO_PKG_VERSION"))
}
