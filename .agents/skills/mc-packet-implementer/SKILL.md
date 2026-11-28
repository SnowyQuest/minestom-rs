---
name: mc-packet-implementer
description: Implement, audit, or fix Minecraft 26.2 (protocol 776) packets and wire codecs in minestom-protocol and wire them into minestom-server. Always use when adding packets, debugging client disconnects or decoder errors, checking packet IDs, auditing StreamCodec combinators, or updating codecs against Mojang 26.2 sources via mcsrc.
---

# Minecraft 26.2 Packet & Codec Implementer

Use this workflow whenever adding a new packet, auditing an existing wire codec, or diagnosing protocol mismatches in `crates/minestom-protocol` and `crates/minestom-server`.

## 1. Verify Mojang 26.2 Source of Truth (`mcsrc` MCP)

If the `mcsrc` MCP server is unavailable, install and configure it following [AGENTS.md](../../../AGENTS.md#3-setting-up-the-mcsrc-mcp-server) before touching packet bytes.

1. Run `mc_versions` and `mc_prepare_version` (`26.2`) if not already prepared.
2. Inspect the Mojang protocol registration builder for the target state (`HandshakeProtocols`, `StatusProtocols`, `LoginProtocols`, `ConfigurationProtocols`, `GameProtocols`) via `mc_search_class` + `mc_read_class` / `mc_read_method`. Confirm exact **numeric packet ID** from `.addPacket(...)` / `.withBundlePacket(...)` sequence and **direction** (`CLIENTBOUND` vs `SERVERBOUND`).
3. Inspect the target Mojang packet class's `STREAM_CODEC` (or `write` + constructor/`decode`) and every referenced nested data codec.
4. Inventory current registrations in this repository and check for ID collisions:
   ```sh
   python .agents/skills/mc-packet-implementer/scripts/check_packet_ids.py --check
   ```

## 2. Translate Mojang Combinators Systematically

Before coding `Encode` / `Decode`, classify every field against Mojang's codec family:

| Mojang Java Combinator | Wire Encoding Rule |
|---|---|
| `ByteBufCodecs.holder(key, directCodec)` | `VarInt(0)` + inline direct payload, OR `VarInt(id + 1)` registry reference |
| `ByteBufCodecs.holderRegistry(key)` / `registry(key)` / `idMapper` | Direct `0`-based `VarInt(id)` (never `+ 1`) |
| `CONTEXT_FREE_STREAM_CODEC` | Inline payload directly, no `Holder` VarInt prefix |
| `ItemStack.OPTIONAL_STREAM_CODEC` | `count` `VarInt` first (`0` = air/empty, stops); if `> 0`, `item_id` + components |
| `ItemStackTemplate.STREAM_CODEC` | `item_id` `VarInt` first, then positive `count` (non-empty only) |
| `HashedStack.STREAM_CODEC` | `bool` present -> `item_id` + `count` + CRC32C component add/remove maps |
| `ByteBufCodecs.TRUSTED_COMPOUND_TAG` / `TAG` | Non-null nameless network NBT (must NOT emit/accept bare `TAG_End` `0x00`) |
| `FriendlyByteBuf.readNbt()` / `OPTIONAL_TAG` | Nullable nameless network NBT (`0x00` = `None`) |
| `ByteBufCodecs.optional(codec)` / `writeOptional` | `bool` tag (`0x00` = `None`, `0x01` + inner payload = `Some`) |
| `writeEnum` / `writeById` vs `writeByte` | `Enum` ordinals use `VarInt` unless explicitly written via `writeByte`/`u8`/`i8` |
| `readUtf()` vs `readUtf(max)` / `stringUtf8(max)` | Unbounded `readUtf()` limit is `32_767`; bounded fields enforce Mojang's exact `max` |
| Packed coords / velocities | Check bit-order (`BlockPos` `X\|Z\|Y`, `SectionPos`, `ChunkPos`, `LpVec3` quantized vs fixed-point) |

### Key Structural Rules

- **Separate cross-state packets:** If a Mojang `common` packet exists in both `Configuration` and `Play` (or carries different IDs/codecs), give each state its own typed `PacketPayload` struct (for example `ClientSettingsPacket` `0x00` Config vs `ClientPlaySettingsPacket` `0x0E` Play).
- **Pre-validate untrusted sizes:** Check collection lengths, byte slices, and string lengths against Mojang's max and `buf.remaining()` before calling `Vec::with_capacity` / allocating. Never `.unwrap()` in `Decode`.
- **Static registries belong in codegen:** Never hardcode Vanilla particle/sound/block/item/attribute ID tables in `minestom-protocol`; verify/update `xtask` and `crates/minestom-data`.

## 3. Place, Export, and Wire Server Handling

1. **Struct & Codec:** Place in the matching `crates/minestom-protocol/src/` domain module (`handshake.rs`, `status.rs`, `login.rs`, `config.rs`, `play.rs`, `block.rs`, `entity.rs`, `inventory.rs`, `chat_command.rs`, `ui_media/`). Derive `PacketMeta` and document numeric ID, `ConnectionState`, and direction in rustdoc.
2. **Re-exports & Registries:** Ensure `crates/minestom-protocol/src/lib.rs` (and `crates/minestom/src/lib.rs` if public) exports new packet types and packet-registry metadata if applicable.
3. **Server Dispatch:** Wire serverbound decoding and event firing into `crates/minestom-server/src/tick/` (`*_packets.rs` or connection state machine), queueing entity/player mutations through FIFO channels (`PlayerRef` / `EntityRef` / `CommandQueue`).

## 4. Test & Verify (Golden Bytes + Fuzz)

Every new or modified packet must include:

1. **Golden-byte tests:** Encode known structs and assert the exact byte-for-byte output against Mojang `26.2` `STREAM_CODEC` layout (including `Holder` inline vs `+1`, nullable vs empty NBT, bitfields, signedness, and field order).
2. **Boundary & malformed-input tests:** Reject truncated buffers, invalid enum discriminants, oversized lengths, and invalid NBT `TAG_End` without panicking.
3. **`proptest` roundtrip:** Fuzz decode(encode(x)) == x across valid domain inputs.
4. **Full validation:**
   ```sh
   python .agents/skills/mc-packet-implementer/scripts/check_packet_ids.py --check
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test -p minestom-protocol
   cargo test --workspace
   ```
