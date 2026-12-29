# Graphwar Universe

GWU explores how one client can draw and play trajectories from rooms with
different mathematical rules. Each room runs one Core, which selects the
modules available to that room.

## Run locally

Use a Rust toolchain with support for the 2024 edition. From the repository root, run

```sh
cargo run -p gwu-roomserver
```

The [RoomServer entry point](crates/roomserver/src/main.rs) currently prints
its version and exits. It does not open a network port.

## Design notes

The first planned experiment uses the same client in two local rooms.
One plots real functions. The other lets players switch between complex
displacement and velocity fields.

- [GWU architecture draft (中文)](docs/gwu-architecture.md) — room lifecycle, module interfaces and the first experiment in section 10.
- [GWX mathematical notes (中文)](docs/gwx-complex-modes.md) — complex trajectories and analytical test cases.
