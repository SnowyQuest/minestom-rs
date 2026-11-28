---
name: minestom-api-port
description: Port a Java Minestom subsystem, manager, event, handle API, or server feature into idiomatic minestom-rs crates following workspace ADRs. Use when implementing new server features, events, entity/world/inventory APIs, designing public Rust builders or handles, or updating docs/PARITY.md.
---

# Minestom Java-to-Rust API Porting Workflow

Use this workflow when bringing a subsystem, API surface, or event from upstream Java Minestom into `minestom-rs`.

## 1. Research Upstream Contract & Vanilla Constraints

1. Query Context7 library `/minestom/minestom` for the upstream Java classes, callbacks, defaults, and lifecycle semantics.
2. If the feature touches MC `26.2` rules, built-in registries, block/item behaviors, or wire packets, inspect Mojang `26.2` sources via `mcsrc` MCP (`mc_search_class`, `mc_list_members`, `mc_read_method`).
3. Inspect existing target modules in `crates/` to match existing naming, error enums, builders, and snapshot/handle patterns before adding types.

## 2. Place Code in the Correct Workspace Layer

Preserve the strict downward dependency DAG documented in [docs/adr/0001-workspace-layout-and-crate-boundaries.md](../../../docs/adr/0001-workspace-layout-and-crate-boundaries.md):

- **Pure primitives & traits** (`crates/minestom-core/`): Generational IDs, coordinates, game modes, shared trait abstractions.
- **Static Vanilla registries** (`crates/minestom-data/`): Generated via `cargo xtask codegen` from `net.minestom:data:26.2-rv3`; never hand-maintain large Vanilla tables.
- **Standalone domain crates** (`minestom-nbt`, `minestom-text`, `minestom-component`, `minestom-registry`, `minestom-world`, `minestom-entity`, `minestom-inventory`, `minestom-command`, `minestom-network`, `minestom-protocol`, etc.): Keep crate-local logic independent of `minestom-server`. Use traits or IDs in `minestom-core` to invert upward dependencies.
- **Runtime orchestration & tick loop** (`crates/minestom-server/`): Scheduling, connection state machine, packet dispatch, `InstanceContainer` runtime, `PlayerRef` / `EntityRef` FIFO channels.
- **Public facade** (`crates/minestom/src/lib.rs`): Re-export stable public types and prelude items cleanly.

## 3. Apply Idiomatic Rust Adaptations

Follow [docs/MIGRATING_FROM_MINESTOM.md](../../../docs/MIGRATING_FROM_MINESTOM.md) and workspace ADRs (`0002`–`0007`):

- **Accessors & Errors:** Drop Java `get_` prefixes (`player.username()`, not `getUsername()`). Represent absence with `Option<T>` and recoverable failure with `Result<T, DomainError>` derived via `thiserror`. Never invent sentinel return values.
- **Value Semantics over Setter Chains:** Prefer immutable value types, small cohesive structs, and builders rather than Java-style mutable getter/setter bags.
- **Composition over Inheritance:** Extend capabilities with traits (`Component`, `CancellableEvent`, `EventNode` filters) rather than subclassing.
- **Lock-Free Tick Ownership:** Never introduce per-entity `Mutex` / `RwLock` fields or global static registries. Queue mutations from async handlers/events through bounded FIFO channels on `PlayerRef` / `EntityRef` / `CommandQueue`; expose read-only off-tick views through immutable `ArcSwap` snapshots.
- **Events:** Define typed event structs in the appropriate domain crate or server module, implement `CancellableEvent` only when cancellation is meaningful, and preserve Mojang/Minestom pre-mutation ordering.
- **Docs & Safety:** Satisfy `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]` (with `RUSTDOCFLAGS=-D warnings`), `clippy::pedantic`, and `tracing` logging instead of `println!`.

## 4. Sync Documentation & Verify End-to-End

1. Update [docs/PARITY.md](../../../docs/PARITY.md) accurately (`done` / `partial` / `planned`, module column, notes) when subsystem scope or parity changes.
2. Add or extend unit tests in the owning crate and server integration tests under `crates/minestom-server/tests/` / `crates/minestom/tests/`.
3. Verify the full workspace quality bar:
   ```sh
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace
   cargo doc --workspace --no-deps --all-features
   ```
   Run `cargo xtask ci` before completing milestone-level work.
