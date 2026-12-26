# One crate for each layer, with a pure domain

`trasker-domain` decides every rule, and it has no database, network, clock or asynchronous code. The caller supplies facts, times and identifiers. The other crates are layers above it, with one module for each concern. The compiler then keeps storage and network code out of the rules, and tests of the rules need no setup.

## Considered Options

- **One `trasker-core` crate.** Nothing stops storage code from entering the rules.
- **One crate for each concern, such as work or flow.** The concerns need each other, and Rust crates cannot depend on each other in a loop.
