# AGENTS.md

Agent guidelines for `minestom-rs`, a clean-room Rust port of Minestom targeting **Minecraft Java Edition `26.2`** (Protocol **`776`**, Data Version **`4903`**, upstream Minestom data `net.minestom:data:26.2-rv3`).

## 1. Architecture & Documentation Map

- Workspace layout: **17 crates + `xtask`** organized in a strict downward dependency DAG. Do not duplicate existing design docs here; read the canonical references before planning cross-crate changes:
  - Crate layers & dependency boundaries: [docs/adr/0001-workspace-layout-and-crate-boundaries.md](docs/adr/0001-workspace-layout-and-crate-boundaries.md) and sibling ADRs in [docs/adr/](docs/adr/)
  - Java Minestom -> idiomatic Rust API mappings: [docs/MIGRATING_FROM_MINESTOM.md](docs/MIGRATING_FROM_MINESTOM.md)
  - Feature parity matrix & module locations: [docs/PARITY.md](docs/PARITY.md)
  - Quick start & build commands: [README.md](README.md)
- Workspace skills live under `.agents/skills/`:
  - `.agents/skills/mc-packet-implementer/` — Implementing or auditing MC `26.2` wire codecs and packet types
  - `.agents/skills/minestom-api-port/` — Porting high-level Minestom Java APIs cleanly into idiomatic Rust

## 2. Dual Source of Truth

Never rely on memory or older Minecraft releases (`1.20.x` / `1.21.x`) for wire layouts or API behavior:

1. **Minecraft `26.2` wire format & Vanilla behavior -> `mcsrc` MCP:** Inspect decompiled Mojang Java sources (`GameProtocols`, `ConfigurationProtocols`, `LoginProtocols`, `HandshakeProtocols`, `StatusProtocols`, and individual `*Packet` `STREAM_CODEC` definitions) directly via the `mcsrc` MCP server.
2. **High-level Minestom architecture & public API semantics -> Context7 (`/minestom/minestom`):** Query upstream Minestom for server/event/instance/entity/command design, then adapt getters, nullability, locks, and inheritance to Rust per [docs/MIGRATING_FROM_MINESTOM.md](docs/MIGRATING_FROM_MINESTOM.md).

## 3. Setting Up the `mcsrc` MCP Server

If `mcsrc` tools (`mc_versions`, `mc_prepare_version`, `mc_search_class`, `mc_list_members`, `mc_read_method`, `mc_read_class`) are missing from your active environment, install and configure the MCP server from `https://github.com/chocodev11/mcsrc`:

- **Prerequisites:** Git and Node.js (`>= 22`; `.nvmrc` targets `v25.1.0`). Do **not** run `./gradlew build` inside `java/` — Gradle is only needed for the standalone web javadoc site, not the MCP server.
- **Clone and prepare dependencies:**
  ```sh
  git clone https://github.com/chocodev11/mcsrc <MCSRC_DIR>
  cd <MCSRC_DIR>
  npm install
  npm run build:mcp
  ```
- **Register Stdio MCP server in `~/.gemini/config/mcp_config.json`:**
  The server uses `stdout` strictly for MCP JSON-RPC and writes diagnostics to `stderr`. Add the following entry under `"mcpServers"` (use an absolute path to `<MCSRC_DIR>/mcp/server.ts`):
  ```json
  {
    "mcpServers": {
      "mcsrc": {
        "command": "node",
        "args": ["--import", "tsx", "<MCSRC_DIR>/mcp/server.ts"],
        "env": {
          "MCSRC_CACHE_DIR": "<OPTIONAL_CACHE_DIR>"
        }
      }
    }
  }
  ```
  Omit `"env"` to use the OS default cache directory (`%LOCALAPPDATA%\mcsrc` on Windows, `$XDG_CACHE_HOME/mcsrc` or `~/.cache/mcsrc` on Unix).
- **Recommended query sequence:** `mc_versions` -> `mc_prepare_version` (once per version, e.g. `26.2`) -> `mc_search_class` -> `mc_list_members` -> `mc_read_method` (prefer method-level reads over full classes; use `mc_changed_classes` / `mc_diff_method` when comparing versions).

## 4. Wire Protocol & Codec Implementation Rules

Apply these family-level invariants whenever adding, fixing, or reviewing packets and codecs in `minestom-protocol`:

1. **Derive packet IDs from Mojang registration order:** Verify packet numeric IDs and direction/state placement directly from Mojang's `*Protocols` builder chains (`addPacket(...)` / `withBundlePacket(...)` sequence). Keep `PacketPayload` registrations synchronized with `xtask`/protocol tables.
2. **Keep connection-state packets separate:** When Mojang reuses a "common" packet in multiple protocol states (e.g., `Configuration` vs `Play`) with distinct packet IDs or codecs, define explicit state-scoped `PacketPayload` structs/IDs rather than branching on magic integers inside dispatchers.
3. **Audit Mojang's `StreamCodec` combinator family before decoding a field:**
   - **Registry & `Holder` codecs:** Distinguish `ByteBufCodecs.holder(key, directCodec)` (`VarInt(0)` = inline direct payload follows; `VarInt(id + 1)` = 1-based registry ID) from `ByteBufCodecs.holderRegistry(key)` / `ByteBufCodecs.registry(key)` / `idMapper` (`0`-based `VarInt(id)` directly) and `CONTEXT_FREE_STREAM_CODEC` (raw payload with no `Holder` prefix).
   - **Item stack variants:** Distinguish `ItemStack.OPTIONAL_STREAM_CODEC` (`count` `VarInt` first; `0` = empty/air with no trailing fields) from `ItemStackTemplate.STREAM_CODEC` (`item_id` first, positive `count`, rejects air), `ItemStack.UNTRUSTED_STREAM_CODEC`, and `HashedStack.STREAM_CODEC` (`bool` + item/count/CRC32C component maps).
   - **Primitives, enums, and bounds:** Verify `writeByte` (`u8`/`i8`) vs `writeEnum`/`writeById` (`VarInt`), signed/unsigned widths, bitmask layouts (`BlockPos`, `SectionPos`, `ChunkPos`, `LpVec3` quantized velocities vs fixed-point/short deltas, `Relative` movement flags), and string length limits (`readUtf()` default `32_767` vs `readUtf(max)` / `stringUtf8(max)`).
   - **NBT codecs:** Distinguish non-null `ByteBufCodecs.TAG` / `TRUSTED_COMPOUND_TAG` (rejects `TAG_End` `0x00`) from nullable `readNbt()` (`0x00` for empty) and `ByteBufCodecs.optional(TAG)` (`bool` prefix). Check whether root names are omitted (network NBT since 1.20.2+).
4. **Generate static tables, don't hand-code them:** Static Vanilla registries, blocks, items, particles, attributes, sounds, and protocol ID metadata belong in `xtask` codegen (`crates/minestom-data`), synced against `net.minestom:data:26.2-rv3`.
5. **Untrusted decoder safety:** Bound every collection, string, byte array, and NBT decode against both Mojang's field limit and `buf.remaining()` before allocating capacity. Return structured protocol errors instead of panicking or `.unwrap()`-ing on malformed client bytes.
6. **Verify against the wire, not just self-roundtrip:** Pair `proptest` fuzz roundtrips with **golden-byte tests** asserting exact serialized byte sequences/ordering matched directly against Mojang's Java `STREAM_CODEC` (roundtrip tests alone pass symmetric bugs!).

## 5. Server, API & Code Quality Rules

- **Strict crate layering:** Respect the downward DAG in `docs/adr/0001`. Lower crates (`minestom-core`, `minestom-protocol`, `minestom-nbt`, `minestom-component`) must never depend on `minestom-server`; invert cross-layer interactions with traits and generational IDs in `minestom-core`.
- **No per-entity locks or global singletons:** External/async/event callers schedule mutations via bounded FIFO command channels (`PlayerRef`, `EntityRef`, `CommandQueue`), and read shared world state via immutable snapshots (`ArcSwap`). Follow `docs/adr/0002` and `docs/adr/0003`.
- **Idiomatic Rust & public facade parity:** Use `Option`/`Result` + `thiserror`, immutable value/builder types, no Java `get_` prefixes, typed `EventNode` filters, and `tracing` diagnostics. Expose supported public APIs cleanly through `crates/minestom/src/lib.rs` and update `docs/PARITY.md` when subsystem status changes.
- **Rust & repository invariants:**
  - `#![forbid(unsafe_code)]` workspace-wide and `#![warn(missing_docs)]` (rustdoc builds with `-D warnings`).
  - Pass `clippy::pedantic` cleanly; prefer early returns, shared helpers over copy-pasted codec/handler branches, and no dead code.
  - Always save files as **UTF-8 without BOM**. Keep existing comments/docstrings intact unless modified code changes their behavior.
  - Only commit/make workspace changes requested for the task; avoid unrequested side effects or extraneous scripts inside `crates/`.

## 6. Verification Checklist

Run targeted checks during iteration and the full CI pipeline before finishing substantive changes:

```sh
cargo xtask codegen --check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps --all-features
```

Or run the full CI gate (requires `cargo-nextest` and `cargo-deny`):

```sh
cargo xtask ci
```
