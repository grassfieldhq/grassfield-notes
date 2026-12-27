# zbus 5.19.0, with one repair of 6.9.0

This is the `zbus` 5.19.0 of crates.io (sha256 of the package:
`5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`, MIT, see `LICENSE`), without its tests, examples and
benches, plus one repair.

**Why it is here.** RUSTSEC-2026-0724: a message whose header has a field or a flag that zbus does not know ended the program's
connection to D-Bus, although the D-Bus specification asks for those to be ignored. The repair is in zbus 6.9.0 only, and the
crates that speak to screen readers (`accesskit_unix`, `atspi`) take zbus 5 only.

**What changed**, in `src/message/`:

- `field_code.rs`, `fields.rs`: a field with an unknown code is read and left out (the code 0 stays an error), as in 6.9.0;
- `header.rs`: an unknown flag is left out, as since 6.0.0.

`Cargo.toml` has no more dev-dependencies, tests, examples and benches. `tests/dbus_header.rs`, at the root of the repository,
checks the repair.

**When to remove it.** As soon as `accesskit_unix` takes zbus 6.9 or later: delete this directory and the `[patch.crates-io]`
section of `Cargo.toml`. Until then, `cargo audit` no longer looks at this copy: a new advisory on zbus 5 has to be read by hand.
