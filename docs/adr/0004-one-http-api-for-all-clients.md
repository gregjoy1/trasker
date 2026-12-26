# One HTTP API for all clients

The command line, the listener, scripts and later user interfaces all use the same HTTP API with JSON, over a Unix socket. There is no private protocol for our own command line. One interface is easier to build, test and protect, and a web user interface can use it immediately.
