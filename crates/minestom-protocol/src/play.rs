//! Play state (`ConnectionState::Play`) packets for protocol 776 (MC 26.2).

use std::collections::BTreeMap;

use bytes::{Buf, BufMut};
use minestom_core::{BlockVec, Difficulty, GameMode, Pos, Vec3};
use minestom_macros::PacketMeta;
use minestom_nbt::NbtTag;
use minestom_text::Component;
use uuid::Uuid;

use crate::config::ClientSettingsPacket;
use crate::login::ProfileProperty;
use crate::{
    ConnectionState, DEFAULT_MAX_STRING_CHARS, Decode, Encode, PacketPayload, ProtocolError,
    read_byte_array, read_prefixed_vec, read_string, read_var_int, read_var_long, write_byte_array,
    write_prefixed_vec, write_string, write_var_int, write_var_long,
};

fn write_vec3<B: BufMut>(buf: &mut B, v: Vec3) -> Result<(), ProtocolError> {
    v.x.encode(buf)?;
    v.y.encode(buf)?;
    v.z.encode(buf)
}

fn read_vec3<B: Buf>(buf: &mut B) -> Result<Vec3, ProtocolError> {
    Ok(Vec3::new(
        f64::decode(buf)?,
        f64::decode(buf)?,
        f64::decode(buf)?,
    ))
}

fn write_long_vec<B: BufMut>(buf: &mut B, items: &[u64]) {
    write_var_int(buf, items.len() as i32);
    for &w in items {
        buf.put_u64(w);
    }
}

fn read_long_vec<B: Buf>(buf: &mut B, max_len: usize) -> Result<Vec<u64>, ProtocolError> {
    let raw_len = read_var_int(buf)?;
    if raw_len < 0 || (raw_len as usize) > max_len {
        return Err(ProtocolError::InvalidLength {
            len: raw_len,
            max: max_len,
        });
    }
    let len = raw_len as usize;
    let byte_len = len.checked_mul(8).ok_or(ProtocolError::UnexpectedEof)?;
    if buf.remaining() < byte_len {
        return Err(ProtocolError::UnexpectedEof);
    }
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(buf.get_u64());
    }
    Ok(out)
}

/// Dimension + block coordinate pair (`WorldPos` in Minestom).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldPos {
    /// Dimension key (e.g. `"minecraft:overworld"`).
    pub dimension: String,
    /// Packed 64-bit block coordinate.
    pub position: BlockVec,
}

impl Encode for WorldPos {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_string(buf, &self.dimension, DEFAULT_MAX_STRING_CHARS)?;
        self.position.encode(buf)
    }
}

impl Decode for WorldPos {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            dimension: read_string(buf, DEFAULT_MAX_STRING_CHARS)?,
            position: BlockVec::decode(buf)?,
        })
    }
}

/// Embedded spawn state inside [`JoinGamePacket`] and `RespawnPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSpawnInfo {
    /// Numeric protocol ID in `minecraft:dimension_type`.
    pub dimension_type: i32,
    /// Dimension identifier (e.g. `"minecraft:overworld"`).
    pub world: String,
    /// First 8 bytes of SHA-256 world seed.
    pub hashed_seed: i64,
    /// Active [`GameMode`].
    pub game_mode: GameMode,
    /// Previous [`GameMode`], if any (`-1` on wire if `None`).
    pub previous_game_mode: Option<GameMode>,
    /// Whether this is a debug-all-block-states world.
    pub is_debug: bool,
    /// Whether this is a superflat world (affects void fog horizon).
    pub is_flat: bool,
    /// Last death location, if any.
    pub death_location: Option<WorldPos>,
    /// Portal cooldown ticks.
    pub portal_cooldown: i32,
    /// Sea level Y coordinate (default `63`).
    pub sea_level: i32,
}

impl Encode for PlayerSpawnInfo {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.dimension_type);
        write_string(buf, &self.world, DEFAULT_MAX_STRING_CHARS)?;
        self.hashed_seed.encode(buf)?;
        (self.game_mode as i8).encode(buf)?;
        let prev = self.previous_game_mode.map_or(-1_i8, |gm| gm as i8);
        prev.encode(buf)?;
        self.is_debug.encode(buf)?;
        self.is_flat.encode(buf)?;
        self.death_location.encode(buf)?;
        write_var_int(buf, self.portal_cooldown);
        write_var_int(buf, self.sea_level);
        Ok(())
    }
}

impl Decode for PlayerSpawnInfo {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let dimension_type = read_var_int(buf)?;
        let world = read_string(buf, DEFAULT_MAX_STRING_CHARS)?;
        let hashed_seed = i64::decode(buf)?;
        let game_mode = GameMode::from_id(i32::from(i8::decode(buf)?))?;
        let prev_raw = i8::decode(buf)?;
        let previous_game_mode = if prev_raw == -1 {
            None
        } else {
            Some(GameMode::from_id(i32::from(prev_raw))?)
        };
        let is_debug = bool::decode(buf)?;
        let is_flat = bool::decode(buf)?;
        let death_location = Option::<WorldPos>::decode(buf)?;
        let portal_cooldown = read_var_int(buf)?;
        let sea_level = read_var_int(buf)?;
        Ok(Self {
            dimension_type,
            world,
            hashed_seed,
            game_mode,
            previous_game_mode,
            is_debug,
            is_flat,
            death_location,
            portal_cooldown,
            sea_level,
        })
    }
}

/// Clientbound `JoinGamePacket` (`0x31` in [`ConnectionState::Play`], MC 26.2).
#[derive(Debug, Clone, PartialEq, Eq, PacketMeta)]
pub struct JoinGamePacket {
    /// Player protocol entity ID.
    pub entity_id: i32,
    /// Whether hardcore hearts are enabled.
    pub is_hardcore: bool,
    /// Dimension identifiers on the server.
    pub worlds: Vec<String>,
    /// Max player count (legacy field, `0` in Minestom).
    pub max_players: i32,
    /// Chunk view distance (`2..=32`).
    pub view_distance: i32,
    /// Simulation distance (`2..=32`).
    pub simulation_distance: i32,
    /// Reduced F3 debug screen flag.
    pub reduced_debug_info: bool,
    /// Show death screen (`true`) vs immediate respawn (`false`).
    pub enable_respawn_screen: bool,
    /// Restrict crafting to unlocked recipes.
    pub do_limited_crafting: bool,
    /// Dimension & game mode spawn info.
    pub spawn_info: PlayerSpawnInfo,
    /// MC 26.2 `onlineMode` flag (`true` in Minestom so tablist heads render).
    pub online_mode: bool,
    /// Whether secure chat is enforced.
    pub enforces_secure_chat: bool,
}

impl PacketPayload for JoinGamePacket {
    const PACKET_ID: i32 = 0x31;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for JoinGamePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.entity_id.encode(buf)?;
        self.is_hardcore.encode(buf)?;
        write_prefixed_vec(buf, &self.worlds, 32_767)?;
        write_var_int(buf, self.max_players);
        write_var_int(buf, self.view_distance);
        write_var_int(buf, self.simulation_distance);
        self.reduced_debug_info.encode(buf)?;
        self.enable_respawn_screen.encode(buf)?;
        self.do_limited_crafting.encode(buf)?;
        self.spawn_info.encode(buf)?;
        self.online_mode.encode(buf)?;
        self.enforces_secure_chat.encode(buf)
    }
}

impl Decode for JoinGamePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: i32::decode(buf)?,
            is_hardcore: bool::decode(buf)?,
            worlds: read_prefixed_vec(buf, 32_767)?,
            max_players: read_var_int(buf)?,
            view_distance: read_var_int(buf)?,
            simulation_distance: read_var_int(buf)?,
            reduced_debug_info: bool::decode(buf)?,
            enable_respawn_screen: bool::decode(buf)?,
            do_limited_crafting: bool::decode(buf)?,
            spawn_info: PlayerSpawnInfo::decode(buf)?,
            online_mode: bool::decode(buf)?,
            enforces_secure_chat: bool::decode(buf)?,
        })
    }
}

/// Clientbound `ServerDifficultyPacket` (`0x0A` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ServerDifficultyPacket {
    /// World [`Difficulty`] (`VarInt` in MC 26.2).
    pub difficulty: Difficulty,
    /// Whether difficulty is locked.
    pub locked: bool,
}

impl PacketPayload for ServerDifficultyPacket {
    const PACKET_ID: i32 = 0x0A;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ServerDifficultyPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.difficulty as i32);
        self.locked.encode(buf)
    }
}

impl Decode for ServerDifficultyPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            difficulty: Difficulty::from_id(read_var_int(buf)?)?,
            locked: bool::decode(buf)?,
        })
    }
}

/// Clientbound `ChunkBatchFinishedPacket` (`0x0B` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ChunkBatchFinishedPacket {
    /// Number of chunks sent since `ChunkBatchStartPacket`.
    pub batch_size: i32,
}

impl PacketPayload for ChunkBatchFinishedPacket {
    const PACKET_ID: i32 = 0x0B;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ChunkBatchFinishedPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.batch_size);
        Ok(())
    }
}

impl Decode for ChunkBatchFinishedPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            batch_size: read_var_int(buf)?,
        })
    }
}

/// Clientbound `ChunkBatchStartPacket` (`0x0C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PacketMeta)]
pub struct ChunkBatchStartPacket;

impl PacketPayload for ChunkBatchStartPacket {
    const PACKET_ID: i32 = 0x0C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ChunkBatchStartPacket {
    fn encode<B: BufMut>(&self, _buf: &mut B) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl Decode for ChunkBatchStartPacket {
    fn decode<B: Buf>(_buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self)
    }
}

/// Clientbound `DisconnectPacket` (`0x20` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct PlayDisconnectPacket {
    /// Disconnect reason component (MC 26.2 NBT).
    pub message: Component,
}

impl PacketPayload for PlayDisconnectPacket {
    const PACKET_ID: i32 = 0x20;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for PlayDisconnectPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.message.encode(buf)
    }
}

impl Decode for PlayDisconnectPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            message: Component::decode(buf)?,
        })
    }
}

/// Game state change reason ordinal in [`ChangeGameStatePacket`] (`0x26`, `ClientboundGameEventPacket`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GameStateReason {
    /// `0` — No respawn block available.
    NoRespawnBlock = 0,
    /// `1` — Start raining (`START_RAINING`).
    BeginRaining = 1,
    /// `2` — Stop raining (`STOP_RAINING`).
    EndRaining = 2,
    /// `3` — Change player game mode.
    ChangeGameMode = 3,
    /// `4` — Win game (`0.0` credits skipped / `1.0` roll credits).
    WinGame = 4,
    /// `5` — Demo screen / control hint event.
    DemoEvent = 5,
    /// `6` — Arrow hit player chime sound.
    PlayArrowHitSound = 6,
    /// `7` — Rain level (`0.0..=1.0`).
    RainLevelChange = 7,
    /// `8` — Thunder level (`0.0..=1.0`).
    ThunderLevelChange = 8,
    /// `9` — Pufferfish sting sound.
    PufferFishSting = 9,
    /// `10` — Elder guardian mining fatigue visual/sound effect.
    GuardianElderEffect = 10,
    /// `11` — Immediate respawn setting (`0.0` disabled / `1.0` enabled).
    ImmediateRespawn = 11,
    /// `12` — Limited crafting recipe rule (`0.0` disabled / `1.0` enabled).
    LimitedCrafting = 12,
    /// `13` — Dismiss "Loading terrain..." screen and begin rendering level chunks!
    LevelChunksLoadStart = 13,
}

impl GameStateReason {
    fn from_id(id: u8) -> Result<Self, ProtocolError> {
        match id {
            0 => Ok(Self::NoRespawnBlock),
            1 => Ok(Self::BeginRaining),
            2 => Ok(Self::EndRaining),
            3 => Ok(Self::ChangeGameMode),
            4 => Ok(Self::WinGame),
            5 => Ok(Self::DemoEvent),
            6 => Ok(Self::PlayArrowHitSound),
            7 => Ok(Self::RainLevelChange),
            8 => Ok(Self::ThunderLevelChange),
            9 => Ok(Self::PufferFishSting),
            10 => Ok(Self::GuardianElderEffect),
            11 => Ok(Self::ImmediateRespawn),
            12 => Ok(Self::LimitedCrafting),
            13 => Ok(Self::LevelChunksLoadStart),
            other => Err(ProtocolError::InvalidDiscriminant {
                type_name: "GameStateReason",
                value: i32::from(other),
            }),
        }
    }
}

/// Clientbound `ChangeGameStatePacket` (`0x26` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct ChangeGameStatePacket {
    /// State change reason (`u8` in MC 26.2).
    pub reason: GameStateReason,
    /// Associated parameter (`0.0` for `LevelChunksLoadStart`).
    pub value: f32,
}

impl PacketPayload for ChangeGameStatePacket {
    const PACKET_ID: i32 = 0x26;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ChangeGameStatePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        buf.put_u8(self.reason as u8);
        self.value.encode(buf)
    }
}

impl Decode for ChangeGameStatePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            reason: GameStateReason::from_id(u8::decode(buf)?)?,
            value: f32::decode(buf)?,
        })
    }
}

/// Clientbound `KeepAlivePacket` (`0x2C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct PlayKeepAlivePacket {
    /// Keep-alive challenge ID.
    pub id: i64,
}

impl PacketPayload for PlayKeepAlivePacket {
    const PACKET_ID: i32 = 0x2C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for PlayKeepAlivePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.id.encode(buf)
    }
}

impl Decode for PlayKeepAlivePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            id: i64::decode(buf)?,
        })
    }
}

/// Heightmap type discriminant inside [`ChunkDataPacket`] (`Heightmap.Type` ordinal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum HeightmapType {
    /// `1` — `WORLD_SURFACE`.
    WorldSurface = 1,
    /// `4` — `MOTION_BLOCKING`.
    MotionBlocking = 4,
    /// `5` — `MOTION_BLOCKING_NO_LEAVES`.
    MotionBlockingNoLeaves = 5,
}

impl HeightmapType {
    const fn from_id(id: i32) -> Result<Self, ProtocolError> {
        match id {
            1 => Ok(Self::WorldSurface),
            4 => Ok(Self::MotionBlocking),
            5 => Ok(Self::MotionBlockingNoLeaves),
            other => Err(ProtocolError::InvalidDiscriminant {
                type_name: "HeightmapType",
                value: other,
            }),
        }
    }
}

/// Block entity record inside [`ChunkDataPacket`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkBlockEntity {
    /// Packed `((local_x & 15) << 4) | (local_z & 15)`.
    pub packed_xz: u8,
    /// World block Y coordinate.
    pub y: i16,
    /// Numeric `minecraft:block_entity_type` ID.
    pub block_entity_type: i32,
    /// Client-visible block entity NBT (`NbtTag::End` if none).
    pub nbt: NbtTag,
}

impl Encode for ChunkBlockEntity {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.packed_xz.encode(buf)?;
        self.y.encode(buf)?;
        write_var_int(buf, self.block_entity_type);
        self.nbt.encode(buf)
    }
}

impl Decode for ChunkBlockEntity {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            packed_xz: u8::decode(buf)?,
            y: i16::decode(buf)?,
            block_entity_type: read_var_int(buf)?,
            nbt: NbtTag::decode(buf)?,
        })
    }
}

/// Sky and block lighting payload inside [`ChunkDataPacket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightData {
    /// BitSet of sections (`min_section - 1 .. max_section + 1`) present in `sky_light`.
    pub sky_mask: Vec<u64>,
    /// BitSet of sections present in `block_light`.
    pub block_mask: Vec<u64>,
    /// BitSet of explicitly all-zero sky light sections.
    pub empty_sky_mask: Vec<u64>,
    /// BitSet of explicitly all-zero block light sections.
    pub empty_block_mask: Vec<u64>,
    /// 2048-byte nibble arrays for each set bit in `sky_mask`.
    pub sky_light: Vec<Vec<u8>>,
    /// 2048-byte nibble arrays for each set bit in `block_light`.
    pub block_light: Vec<Vec<u8>>,
}

impl LightData {
    /// Constructs full-daylight (`0xFF` = level 15) sky light for `section_count` vertical sections
    /// (plus the 2 boundary light sections below & above), so flat worlds render brightly lit.
    #[must_use]
    pub fn full_skylight(section_count: usize) -> Self {
        let total_light_sections = section_count + 2;
        let num_words = total_light_sections.div_ceil(64);
        let mut sky_mask = vec![0_u64; num_words];
        for i in 0..total_light_sections {
            sky_mask[i / 64] |= 1_u64 << (i % 64);
        }
        let sky_light = vec![vec![0xFF_u8; 2048]; total_light_sections];
        let mut empty_block_mask = vec![0_u64; num_words];
        for i in 0..total_light_sections {
            empty_block_mask[i / 64] |= 1_u64 << (i % 64);
        }
        Self {
            sky_mask,
            block_mask: Vec::new(),
            empty_sky_mask: Vec::new(),
            empty_block_mask,
            sky_light,
            block_light: Vec::new(),
        }
    }
}

impl Encode for LightData {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_long_vec(buf, &self.sky_mask);
        write_long_vec(buf, &self.block_mask);
        write_long_vec(buf, &self.empty_sky_mask);
        write_long_vec(buf, &self.empty_block_mask);
        write_var_int(buf, self.sky_light.len() as i32);
        for arr in &self.sky_light {
            write_byte_array(buf, arr, 2048)?;
        }
        write_var_int(buf, self.block_light.len() as i32);
        for arr in &self.block_light {
            write_byte_array(buf, arr, 2048)?;
        }
        Ok(())
    }
}

impl Decode for LightData {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let sky_mask = read_long_vec(buf, 8)?;
        let block_mask = read_long_vec(buf, 8)?;
        let empty_sky_mask = read_long_vec(buf, 8)?;
        let empty_block_mask = read_long_vec(buf, 8)?;

        let sky_count = read_var_int(buf)?;
        if !(0..=256).contains(&sky_count) {
            return Err(ProtocolError::InvalidLength {
                len: sky_count,
                max: 256,
            });
        }
        let mut sky_light = Vec::with_capacity(sky_count as usize);
        for _ in 0..sky_count {
            sky_light.push(read_byte_array(buf, 2048)?);
        }

        let block_count = read_var_int(buf)?;
        if !(0..=256).contains(&block_count) {
            return Err(ProtocolError::InvalidLength {
                len: block_count,
                max: 256,
            });
        }
        let mut block_light = Vec::with_capacity(block_count as usize);
        for _ in 0..block_count {
            block_light.push(read_byte_array(buf, 2048)?);
        }

        Ok(Self {
            sky_mask,
            block_mask,
            empty_sky_mask,
            empty_block_mask,
            sky_light,
            block_light,
        })
    }
}

/// Clientbound `ChunkDataPacket` (`0x2D` in [`ConnectionState::Play`], MC 26.2).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct ChunkDataPacket {
    /// Chunk X coordinate.
    pub chunk_x: i32,
    /// Chunk Z coordinate.
    pub chunk_z: i32,
    /// Binary heightmap entries `(HeightmapType, packed_u64_words)`.
    pub heightmaps: Vec<(HeightmapType, Vec<u64>)>,
    /// Concatenated serialized `Section` bytes (`min_section..max_section`).
    pub sections_data: Vec<u8>,
    /// Client-visible block entities in this chunk.
    pub block_entities: Vec<ChunkBlockEntity>,
    /// Sky and block lighting arrays.
    pub light_data: LightData,
}

impl PacketPayload for ChunkDataPacket {
    const PACKET_ID: i32 = 0x2D;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ChunkDataPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.chunk_x.encode(buf)?;
        self.chunk_z.encode(buf)?;
        write_var_int(buf, self.heightmaps.len() as i32);
        for (hm_type, words) in &self.heightmaps {
            write_var_int(buf, *hm_type as i32);
            write_long_vec(buf, words);
        }
        write_byte_array(buf, &self.sections_data, 2_097_151)?;
        write_prefixed_vec(buf, &self.block_entities, 65_536)?;
        self.light_data.encode(buf)
    }
}

impl Decode for ChunkDataPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let chunk_x = i32::decode(buf)?;
        let chunk_z = i32::decode(buf)?;
        let hm_count = read_var_int(buf)?;
        if !(0..=6).contains(&hm_count) {
            return Err(ProtocolError::InvalidLength {
                len: hm_count,
                max: 6,
            });
        }
        let mut heightmaps = Vec::with_capacity(hm_count as usize);
        for _ in 0..hm_count {
            let hm_type = HeightmapType::from_id(read_var_int(buf)?)?;
            let words = read_long_vec(buf, 64)?;
            heightmaps.push((hm_type, words));
        }
        let sections_data = read_byte_array(buf, 2_097_151)?;
        let block_entities = read_prefixed_vec(buf, 65_536)?;
        let light_data = LightData::decode(buf)?;
        Ok(Self {
            chunk_x,
            chunk_z,
            heightmaps,
            sections_data,
            block_entities,
            light_data,
        })
    }
}

/// Clientbound `PlayerAbilitiesPacket` (`0x40` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct PlayerAbilitiesPacket {
    /// Bitmask (`0x01` invulnerable, `0x02` flying, `0x04` allowFlying, `0x08` instantBreak).
    pub flags: u8,
    /// Flying speed (default `0.05`).
    pub flying_speed: f32,
    /// Field-of-view / walking speed modifier (default `0.1`).
    pub walking_speed: f32,
}

impl Default for PlayerAbilitiesPacket {
    fn default() -> Self {
        Self {
            flags: 0,
            flying_speed: 0.05,
            walking_speed: 0.1,
        }
    }
}

impl PacketPayload for PlayerAbilitiesPacket {
    const PACKET_ID: i32 = 0x40;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for PlayerAbilitiesPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.flags.encode(buf)?;
        self.flying_speed.encode(buf)?;
        self.walking_speed.encode(buf)
    }
}

impl Decode for PlayerAbilitiesPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            flags: u8::decode(buf)?,
            flying_speed: f32::decode(buf)?,
            walking_speed: f32::decode(buf)?,
        })
    }
}

/// Action bitflags inside [`PlayerInfoUpdatePacket`] (`0x46`, `ClientboundPlayerInfoUpdatePacket`).
pub mod player_info_actions {
    /// `0x01` — Add player profile (`name` + `properties`).
    pub const ADD_PLAYER: u8 = 0x01;
    /// `0x02` — Initialize signed chat session (`RemoteChatSession.Data`).
    pub const INITIALIZE_CHAT: u8 = 0x02;
    /// `0x04` — Update active game mode.
    pub const UPDATE_GAME_MODE: u8 = 0x04;
    /// `0x08` — Update tablist visibility (`listed`).
    pub const UPDATE_LISTED: u8 = 0x08;
    /// `0x10` — Update player ping latency (ms).
    pub const UPDATE_LATENCY: u8 = 0x10;
    /// `0x20` — Update tablist custom display name.
    pub const UPDATE_DISPLAY_NAME: u8 = 0x20;
    /// `0x40` — Update tablist sort order.
    pub const UPDATE_LIST_ORDER: u8 = 0x40;
    /// `0x80` — Update hat model layer visibility (`show_hat`).
    pub const UPDATE_HAT: u8 = 0x80;
    /// Common player-join mask (`ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED`).
    pub const JOIN_DEFAULT: u8 = ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED;
}

/// Optional signed chat session payload inside [`PlayerInfoEntry`] (`RemoteChatSession.Data`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSessionData {
    /// Chat session UUID.
    pub session_id: Uuid,
    /// Public key expiry timestamp (Unix epoch milliseconds).
    pub expires_at_millis: i64,
    /// X.509 RSA public key bytes (max 512 bytes).
    pub public_key: Vec<u8>,
    /// Mojang public key signature bytes (max 4096 bytes).
    pub key_signature: Vec<u8>,
}

impl Encode for ChatSessionData {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.session_id.encode(buf)?;
        self.expires_at_millis.encode(buf)?;
        write_byte_array(buf, &self.public_key, 512)?;
        write_byte_array(buf, &self.key_signature, 4096)
    }
}

impl Decode for ChatSessionData {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            session_id: Uuid::decode(buf)?,
            expires_at_millis: i64::decode(buf)?,
            public_key: read_byte_array(buf, 512)?,
            key_signature: read_byte_array(buf, 4096)?,
        })
    }
}

/// Entry inside [`PlayerInfoUpdatePacket`] (`0x46` in [`ConnectionState::Play`]).
///
/// Only the fields corresponding to bits enabled in `PlayerInfoUpdatePacket::actions` are
/// serialized/deserialized on the wire in ascending bit order (`0x01..=0x80`).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct PlayerInfoEntry {
    /// Player UUID.
    pub uuid: Uuid,
    /// Player username (`1..=16`, used when [`player_info_actions::ADD_PLAYER`] is set).
    pub username: String,
    /// Skin/profile properties (`ADD_PLAYER`).
    pub properties: Vec<ProfileProperty>,
    /// Optional chat session (`INITIALIZE_CHAT`).
    pub chat_session: Option<ChatSessionData>,
    /// Active [`GameMode`] (`UPDATE_GAME_MODE`).
    pub game_mode: GameMode,
    /// Whether shown in the tablist (`UPDATE_LISTED`).
    pub listed: bool,
    /// Ping latency in milliseconds (`UPDATE_LATENCY`).
    pub latency: i32,
    /// Optional tablist display name (`UPDATE_DISPLAY_NAME`).
    pub display_name: Option<Component>,
    /// Tablist sort priority (`UPDATE_LIST_ORDER`).
    pub list_order: i32,
    /// Whether the hat layer renders (`UPDATE_HAT`).
    pub show_hat: bool,
}

impl PlayerInfoEntry {
    /// Creates an entry with defaults for `uuid`, suitable for partial updates.
    #[must_use]
    pub const fn for_uuid(uuid: Uuid) -> Self {
        Self {
            uuid,
            username: String::new(),
            properties: Vec::new(),
            chat_session: None,
            game_mode: GameMode::Survival,
            listed: false,
            latency: 0,
            display_name: None,
            list_order: 0,
            show_hat: false,
        }
    }

    /// Creates a join/tablist entry carrying profile, game mode, and `listed` state.
    #[must_use]
    pub fn add_player(
        uuid: Uuid,
        username: String,
        properties: Vec<ProfileProperty>,
        game_mode: GameMode,
        listed: bool,
    ) -> Self {
        Self {
            username,
            properties,
            game_mode,
            listed,
            ..Self::for_uuid(uuid)
        }
    }
}

/// Clientbound `PlayerInfoUpdatePacket` (`0x46` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct PlayerInfoUpdatePacket {
    /// Bitmask of enabled [`player_info_actions`] (`FixedBitSet(8)` on wire).
    pub actions: u8,
    /// Player entries to add or update.
    pub entries: Vec<PlayerInfoEntry>,
}

impl PlayerInfoUpdatePacket {
    /// Builds a [`player_info_actions::JOIN_DEFAULT`] (`0x0D`) player-info packet.
    #[must_use]
    pub const fn add_players(entries: Vec<PlayerInfoEntry>) -> Self {
        Self {
            actions: player_info_actions::JOIN_DEFAULT,
            entries,
        }
    }

    /// Builds an [`player_info_actions::UPDATE_GAME_MODE`] (`0x04`) packet.
    #[must_use]
    pub fn update_game_modes(updates: impl IntoIterator<Item = (Uuid, GameMode)>) -> Self {
        Self {
            actions: player_info_actions::UPDATE_GAME_MODE,
            entries: updates
                .into_iter()
                .map(|(uuid, game_mode)| PlayerInfoEntry {
                    game_mode,
                    ..PlayerInfoEntry::for_uuid(uuid)
                })
                .collect(),
        }
    }
}

impl PacketPayload for PlayerInfoUpdatePacket {
    const PACKET_ID: i32 = 0x46;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for PlayerInfoUpdatePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        buf.put_u8(self.actions);
        write_var_int(buf, self.entries.len() as i32);
        for e in &self.entries {
            e.uuid.encode(buf)?;
            if (self.actions & player_info_actions::ADD_PLAYER) != 0 {
                write_string(buf, &e.username, 16)?;
                write_prefixed_vec(buf, &e.properties, 16)?;
            }
            if (self.actions & player_info_actions::INITIALIZE_CHAT) != 0 {
                e.chat_session.encode(buf)?;
            }
            if (self.actions & player_info_actions::UPDATE_GAME_MODE) != 0 {
                write_var_int(buf, e.game_mode as i32);
            }
            if (self.actions & player_info_actions::UPDATE_LISTED) != 0 {
                e.listed.encode(buf)?;
            }
            if (self.actions & player_info_actions::UPDATE_LATENCY) != 0 {
                write_var_int(buf, e.latency);
            }
            if (self.actions & player_info_actions::UPDATE_DISPLAY_NAME) != 0 {
                e.display_name.encode(buf)?;
            }
            if (self.actions & player_info_actions::UPDATE_LIST_ORDER) != 0 {
                write_var_int(buf, e.list_order);
            }
            if (self.actions & player_info_actions::UPDATE_HAT) != 0 {
                e.show_hat.encode(buf)?;
            }
        }
        Ok(())
    }
}

impl Decode for PlayerInfoUpdatePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let actions = u8::decode(buf)?;
        let count = read_var_int(buf)?;
        if !(0..=1024).contains(&count) {
            return Err(ProtocolError::InvalidLength {
                len: count,
                max: 1024,
            });
        }
        let mut entries = Vec::with_capacity((count as usize).min(buf.remaining()));
        for _ in 0..count {
            let uuid = Uuid::decode(buf)?;
            let mut entry = PlayerInfoEntry::for_uuid(uuid);
            if (actions & player_info_actions::ADD_PLAYER) != 0 {
                entry.username = read_string(buf, 16)?;
                entry.properties = read_prefixed_vec(buf, 16)?;
            }
            if (actions & player_info_actions::INITIALIZE_CHAT) != 0 {
                entry.chat_session = Option::<ChatSessionData>::decode(buf)?;
            }
            if (actions & player_info_actions::UPDATE_GAME_MODE) != 0 {
                entry.game_mode = GameMode::from_id(read_var_int(buf)?)?;
            }
            if (actions & player_info_actions::UPDATE_LISTED) != 0 {
                entry.listed = bool::decode(buf)?;
            }
            if (actions & player_info_actions::UPDATE_LATENCY) != 0 {
                entry.latency = read_var_int(buf)?;
            }
            if (actions & player_info_actions::UPDATE_DISPLAY_NAME) != 0 {
                entry.display_name = Option::<Component>::decode(buf)?;
            }
            if (actions & player_info_actions::UPDATE_LIST_ORDER) != 0 {
                entry.list_order = read_var_int(buf)?;
            }
            if (actions & player_info_actions::UPDATE_HAT) != 0 {
                entry.show_hat = bool::decode(buf)?;
            }
            entries.push(entry);
        }
        Ok(Self { actions, entries })
    }
}

/// Clientbound `UnloadChunkPacket` (`0x25` in [`ConnectionState::Play`], `ForgetLevelChunk`).
///
/// Per `UnloadChunkPacket.java`, Minecraft writes `chunk_z` (`i32`) BEFORE `chunk_x` (`i32`)
/// because the client decodes the coordinate pair as a single packed big-endian `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct UnloadChunkPacket {
    /// Chunk X coordinate.
    pub chunk_x: i32,
    /// Chunk Z coordinate.
    pub chunk_z: i32,
}

impl PacketPayload for UnloadChunkPacket {
    const PACKET_ID: i32 = 0x25;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for UnloadChunkPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.chunk_z.encode(buf)?;
        self.chunk_x.encode(buf)
    }
}

impl Decode for UnloadChunkPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let chunk_z = i32::decode(buf)?;
        let chunk_x = i32::decode(buf)?;
        Ok(Self { chunk_x, chunk_z })
    }
}

/// Clientbound `PlayerPositionAndLookPacket` (`0x48` in [`ConnectionState::Play`], Synchronize Player Position).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct PlayerPositionAndLookPacket {
    /// Teleport correlation ID echoed in [`ClientTeleportConfirmPacket`].
    pub teleport_id: i32,
    /// Target position.
    pub position: Vec3,
    /// Target velocity delta (`Vec3::ZERO` for absolute teleports).
    pub delta: Vec3,
    /// Target yaw in degrees.
    pub yaw: f32,
    /// Target pitch in degrees.
    pub pitch: f32,
    /// Relative teleport flags (`0` for all-absolute coordinates).
    pub flags: i32,
}

impl PacketPayload for PlayerPositionAndLookPacket {
    const PACKET_ID: i32 = 0x48;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for PlayerPositionAndLookPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.teleport_id);
        write_vec3(buf, self.position)?;
        write_vec3(buf, self.delta)?;
        self.yaw.encode(buf)?;
        self.pitch.encode(buf)?;
        self.flags.encode(buf)
    }
}

impl Decode for PlayerPositionAndLookPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            teleport_id: read_var_int(buf)?,
            position: read_vec3(buf)?,
            delta: read_vec3(buf)?,
            yaw: f32::decode(buf)?,
            pitch: f32::decode(buf)?,
            flags: i32::decode(buf)?,
        })
    }
}

/// Clientbound `UpdateViewPositionPacket` (`0x5E` in [`ConnectionState::Play`], Set Center Chunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct UpdateViewPositionPacket {
    /// Center chunk X coordinate.
    pub chunk_x: i32,
    /// Center chunk Z coordinate.
    pub chunk_z: i32,
}

impl PacketPayload for UpdateViewPositionPacket {
    const PACKET_ID: i32 = 0x5E;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for UpdateViewPositionPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.chunk_x);
        write_var_int(buf, self.chunk_z);
        Ok(())
    }
}

impl Decode for UpdateViewPositionPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            chunk_x: read_var_int(buf)?,
            chunk_z: read_var_int(buf)?,
        })
    }
}

/// Clientbound `SpawnPositionPacket` (`0x61` in [`ConnectionState::Play`], MC 26.2).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct SpawnPositionPacket {
    /// World spawn dimension and block coordinate.
    pub world_pos: WorldPos,
    /// Compass/spawn yaw angle.
    pub yaw: f32,
    /// Spawn pitch angle.
    pub pitch: f32,
}

impl PacketPayload for SpawnPositionPacket {
    const PACKET_ID: i32 = 0x61;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for SpawnPositionPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.world_pos.encode(buf)?;
        self.yaw.encode(buf)?;
        self.pitch.encode(buf)
    }
}

impl Decode for SpawnPositionPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            world_pos: WorldPos::decode(buf)?,
            yaw: f32::decode(buf)?,
            pitch: f32::decode(buf)?,
        })
    }
}

/// Clientbound `UpdateHealthPacket` (`0x68` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct UpdateHealthPacket {
    /// Health points (`0.0..=20.0`).
    pub health: f32,
    /// Hunger bar (`0..=20`).
    pub food: i32,
    /// Food saturation (`0.0..=5.0`).
    pub food_saturation: f32,
}

impl PacketPayload for UpdateHealthPacket {
    const PACKET_ID: i32 = 0x68;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for UpdateHealthPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.health.encode(buf)?;
        write_var_int(buf, self.food);
        self.food_saturation.encode(buf)
    }
}

impl Decode for UpdateHealthPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            health: f32::decode(buf)?,
            food: read_var_int(buf)?,
            food_saturation: f32::decode(buf)?,
        })
    }
}

/// Serverbound `ClientTeleportConfirmPacket` (`0x00` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ClientTeleportConfirmPacket {
    /// Confirmed `teleport_id`.
    pub teleport_id: i32,
}

impl PacketPayload for ClientTeleportConfirmPacket {
    const PACKET_ID: i32 = 0x00;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientTeleportConfirmPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.teleport_id);
        Ok(())
    }
}

impl Decode for ClientTeleportConfirmPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            teleport_id: read_var_int(buf)?,
        })
    }
}

/// Serverbound `ClientChunkBatchReceivedPacket` (`0x0B` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct ClientChunkBatchReceivedPacket {
    /// Desired chunks per tick reported by client bandwidth estimator.
    pub chunks_per_tick: f32,
}

impl PacketPayload for ClientChunkBatchReceivedPacket {
    const PACKET_ID: i32 = 0x0B;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientChunkBatchReceivedPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.chunks_per_tick.encode(buf)
    }
}

impl Decode for ClientChunkBatchReceivedPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            chunks_per_tick: f32::decode(buf)?,
        })
    }
}

/// Serverbound `ClientTickEndPacket` (`0x0D` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PacketMeta)]
pub struct ClientTickEndPacket;

impl PacketPayload for ClientTickEndPacket {
    const PACKET_ID: i32 = 0x0D;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientTickEndPacket {
    fn encode<B: BufMut>(&self, _buf: &mut B) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl Decode for ClientTickEndPacket {
    fn decode<B: Buf>(_buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self)
    }
}

/// Serverbound `ClientKeepAlivePacket` (`0x1C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ClientPlayKeepAlivePacket {
    /// Echoed keep-alive ID.
    pub id: i64,
}

impl PacketPayload for ClientPlayKeepAlivePacket {
    const PACKET_ID: i32 = 0x1C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayKeepAlivePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.id.encode(buf)
    }
}

impl Decode for ClientPlayKeepAlivePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            id: i64::decode(buf)?,
        })
    }
}

/// Serverbound `ClientPlayerPositionPacket` (`0x1E` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct ClientPlayerPositionPacket {
    /// Reported `(x, y, z)` feet position.
    pub position: Vec3,
    /// Bit 0 = `on_ground`, Bit 1 = `horizontal_collision`.
    pub flags: u8,
}

impl PacketPayload for ClientPlayerPositionPacket {
    const PACKET_ID: i32 = 0x1E;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayerPositionPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_vec3(buf, self.position)?;
        self.flags.encode(buf)
    }
}

impl Decode for ClientPlayerPositionPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let position = read_vec3(buf)?;
        if !position.x.is_finite() || !position.y.is_finite() || !position.z.is_finite() {
            return Err(ProtocolError::InvalidField(
                "non-finite player position".to_owned(),
            ));
        }
        Ok(Self {
            position,
            flags: u8::decode(buf)?,
        })
    }
}

/// Serverbound `ClientPlayerPositionAndRotationPacket` (`0x1F` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct ClientPlayerPositionAndRotationPacket {
    /// Reported `(x, y, z, yaw, pitch)`.
    pub position: Pos,
    /// Bit 0 = `on_ground`, Bit 1 = `horizontal_collision`.
    pub flags: u8,
}

impl PacketPayload for ClientPlayerPositionAndRotationPacket {
    const PACKET_ID: i32 = 0x1F;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayerPositionAndRotationPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.position.x.encode(buf)?;
        self.position.y.encode(buf)?;
        self.position.z.encode(buf)?;
        self.position.yaw.encode(buf)?;
        self.position.pitch.encode(buf)?;
        self.flags.encode(buf)
    }
}

impl Decode for ClientPlayerPositionAndRotationPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let x = f64::decode(buf)?;
        let y = f64::decode(buf)?;
        let z = f64::decode(buf)?;
        let yaw = f32::decode(buf)?;
        let pitch = f32::decode(buf)?;
        if !x.is_finite()
            || !y.is_finite()
            || !z.is_finite()
            || !yaw.is_finite()
            || !pitch.is_finite()
        {
            return Err(ProtocolError::InvalidField(
                "non-finite player pos/rot".to_owned(),
            ));
        }
        Ok(Self {
            position: Pos::with_look(x, y, z, yaw, pitch),
            flags: u8::decode(buf)?,
        })
    }
}

/// Serverbound `ClientPlayerRotationPacket` (`0x20` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct ClientPlayerRotationPacket {
    /// Yaw in degrees.
    pub yaw: f32,
    /// Pitch in degrees.
    pub pitch: f32,
    /// Bit 0 = `on_ground`, Bit 1 = `horizontal_collision`.
    pub flags: u8,
}

impl PacketPayload for ClientPlayerRotationPacket {
    const PACKET_ID: i32 = 0x20;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayerRotationPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.yaw.encode(buf)?;
        self.pitch.encode(buf)?;
        self.flags.encode(buf)
    }
}

impl Decode for ClientPlayerRotationPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let yaw = f32::decode(buf)?;
        let pitch = f32::decode(buf)?;
        if !yaw.is_finite() || !pitch.is_finite() {
            return Err(ProtocolError::InvalidField(
                "non-finite player rotation".to_owned(),
            ));
        }
        Ok(Self {
            yaw,
            pitch,
            flags: u8::decode(buf)?,
        })
    }
}

/// Serverbound `ClientPlayerPositionStatusPacket` (`0x21` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ClientPlayerPositionStatusPacket {
    /// Bit 0 = `on_ground`, Bit 1 = `horizontal_collision`.
    pub flags: u8,
}

impl PacketPayload for ClientPlayerPositionStatusPacket {
    const PACKET_ID: i32 = 0x21;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayerPositionStatusPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.flags.encode(buf)
    }
}

impl Decode for ClientPlayerPositionStatusPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            flags: u8::decode(buf)?,
        })
    }
}

/// Serverbound `ClientPlayerLoadedPacket` (`0x2C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PacketMeta)]
pub struct ClientPlayerLoadedPacket;

impl PacketPayload for ClientPlayerLoadedPacket {
    const PACKET_ID: i32 = 0x2C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlayerLoadedPacket {
    fn encode<B: BufMut>(&self, _buf: &mut B) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl Decode for ClientPlayerLoadedPacket {
    fn decode<B: Buf>(_buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self)
    }
}

/// Clientbound `InitializeWorldBorderPacket` (`0x2B` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct InitializeWorldBorderPacket {
    /// Center X coordinate.
    pub x: f64,
    /// Center Z coordinate.
    pub z: f64,
    /// Previous diameter.
    pub old_diameter: f64,
    /// Target diameter.
    pub new_diameter: f64,
    /// Lerp duration in milliseconds (`0` for instant).
    pub speed: i64,
    /// Portal teleport boundary (`29_999_984` default).
    pub portal_teleport_boundary: i32,
    /// Warning time in seconds.
    pub warning_time: i32,
    /// Warning distance in blocks.
    pub warning_blocks: i32,
}

impl PacketPayload for InitializeWorldBorderPacket {
    const PACKET_ID: i32 = 0x2B;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for InitializeWorldBorderPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.x.encode(buf)?;
        self.z.encode(buf)?;
        self.old_diameter.encode(buf)?;
        self.new_diameter.encode(buf)?;
        write_var_long(buf, self.speed);
        write_var_int(buf, self.portal_teleport_boundary);
        write_var_int(buf, self.warning_time);
        write_var_int(buf, self.warning_blocks);
        Ok(())
    }
}

impl Decode for InitializeWorldBorderPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: f64::decode(buf)?,
            z: f64::decode(buf)?,
            old_diameter: f64::decode(buf)?,
            new_diameter: f64::decode(buf)?,
            speed: read_var_long(buf)?,
            portal_teleport_boundary: read_var_int(buf)?,
            warning_time: read_var_int(buf)?,
            warning_blocks: read_var_int(buf)?,
        })
    }
}

/// Clientbound `UpdateLightPacket` (`0x30` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, PartialEq, Eq, PacketMeta)]
pub struct UpdateLightPacket {
    /// Chunk X coordinate.
    pub chunk_x: i32,
    /// Chunk Z coordinate.
    pub chunk_z: i32,
    /// Updated sky & block light sections.
    pub light_data: LightData,
}

impl PacketPayload for UpdateLightPacket {
    const PACKET_ID: i32 = 0x30;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for UpdateLightPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.chunk_x);
        write_var_int(buf, self.chunk_z);
        self.light_data.encode(buf)
    }
}

impl Decode for UpdateLightPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            chunk_x: read_var_int(buf)?,
            chunk_z: read_var_int(buf)?,
            light_data: LightData::decode(buf)?,
        })
    }
}

/// Clientbound `WorldBorderCenterPacket` (`0x58` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct WorldBorderCenterPacket {
    /// Center X coordinate.
    pub x: f64,
    /// Center Z coordinate.
    pub z: f64,
}

impl PacketPayload for WorldBorderCenterPacket {
    const PACKET_ID: i32 = 0x58;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for WorldBorderCenterPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.x.encode(buf)?;
        self.z.encode(buf)
    }
}

impl Decode for WorldBorderCenterPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: f64::decode(buf)?,
            z: f64::decode(buf)?,
        })
    }
}

/// Clientbound `WorldBorderLerpSizePacket` (`0x59` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct WorldBorderLerpSizePacket {
    /// Starting diameter.
    pub old_diameter: f64,
    /// Target diameter.
    pub new_diameter: f64,
    /// Lerp duration in milliseconds.
    pub speed: i64,
}

impl PacketPayload for WorldBorderLerpSizePacket {
    const PACKET_ID: i32 = 0x59;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for WorldBorderLerpSizePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.old_diameter.encode(buf)?;
        self.new_diameter.encode(buf)?;
        write_var_long(buf, self.speed);
        Ok(())
    }
}

impl Decode for WorldBorderLerpSizePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            old_diameter: f64::decode(buf)?,
            new_diameter: f64::decode(buf)?,
            speed: read_var_long(buf)?,
        })
    }
}

/// Clientbound `WorldBorderSizePacket` (`0x5A` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, PacketMeta)]
pub struct WorldBorderSizePacket {
    /// New diameter.
    pub diameter: f64,
}

impl PacketPayload for WorldBorderSizePacket {
    const PACKET_ID: i32 = 0x5A;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for WorldBorderSizePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.diameter.encode(buf)
    }
}

impl Decode for WorldBorderSizePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            diameter: f64::decode(buf)?,
        })
    }
}

/// Clientbound `WorldBorderWarningDelayPacket` (`0x5B` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct WorldBorderWarningDelayPacket {
    /// Warning time in seconds.
    pub warning_time: i32,
}

impl PacketPayload for WorldBorderWarningDelayPacket {
    const PACKET_ID: i32 = 0x5B;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for WorldBorderWarningDelayPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.warning_time);
        Ok(())
    }
}

impl Decode for WorldBorderWarningDelayPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            warning_time: read_var_int(buf)?,
        })
    }
}

/// Clientbound `WorldBorderWarningReachPacket` (`0x5C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct WorldBorderWarningReachPacket {
    /// Warning distance in blocks.
    pub warning_blocks: i32,
}

impl PacketPayload for WorldBorderWarningReachPacket {
    const PACKET_ID: i32 = 0x5C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for WorldBorderWarningReachPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.warning_blocks);
        Ok(())
    }
}

impl Decode for WorldBorderWarningReachPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            warning_blocks: read_var_int(buf)?,
        })
    }
}

/// State of a single `minecraft:world_clock` inside [`SetTimePacket`] (MC 26.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockState {
    /// Total ticks elapsed on this clock (e.g. `0..24_000` day time).
    pub total_ticks: i64,
    /// Partial sub-tick fraction (`0.0` on full sync).
    pub partial_tick: f32,
    /// Tick progression rate (`1.0` = normal 20 TPS, `0.0` = frozen `doDaylightCycle=false`).
    pub rate: f32,
}

impl Encode for ClockState {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_long(buf, self.total_ticks);
        self.partial_tick.encode(buf)?;
        self.rate.encode(buf)
    }
}

impl Decode for ClockState {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            total_ticks: read_var_long(buf)?,
            partial_tick: f32::decode(buf)?,
            rate: f32::decode(buf)?,
        })
    }
}

/// Clientbound `SetTimePacket` (`0x71` in [`ConnectionState::Play`], MC 26.2 multi-clock format!).
#[derive(Debug, Clone, PartialEq, PacketMeta)]
pub struct SetTimePacket {
    /// Total world game time in ticks.
    pub game_time: i64,
    /// Map of `(world_clock_registry_id -> ClockState)` (`0` = `minecraft:overworld`, `1` = `minecraft:the_end`).
    pub clocks: BTreeMap<i32, ClockState>,
}

impl SetTimePacket {
    /// Constructs a standard Overworld [`SetTimePacket`] (`clock_id = 0` = `minecraft:overworld`).
    #[must_use]
    pub fn overworld(game_time: i64, day_ticks: i64, rate: f32) -> Self {
        let mut clocks = BTreeMap::new();
        clocks.insert(
            0,
            ClockState {
                total_ticks: day_ticks,
                partial_tick: 0.0,
                rate,
            },
        );
        Self { game_time, clocks }
    }
}

impl PacketPayload for SetTimePacket {
    const PACKET_ID: i32 = 0x71;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for SetTimePacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        if self.clocks.len() > 64 {
            return Err(ProtocolError::InvalidLength {
                len: self.clocks.len() as i32,
                max: 64,
            });
        }
        self.game_time.encode(buf)?;
        write_var_int(buf, self.clocks.len() as i32);
        for (&clock_id, state) in &self.clocks {
            write_var_int(buf, clock_id);
            state.encode(buf)?;
        }
        Ok(())
    }
}

impl Decode for SetTimePacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let game_time = i64::decode(buf)?;
        let len = read_var_int(buf)?;
        if !(0..=64).contains(&len) {
            return Err(ProtocolError::InvalidLength { len, max: 64 });
        }
        let mut clocks = BTreeMap::new();
        for _ in 0..len {
            let cid = read_var_int(buf)?;
            let state = ClockState::decode(buf)?;
            clocks.insert(cid, state);
        }
        Ok(Self { game_time, clocks })
    }
}

/// Clientbound `RespawnPacket` (`0x52` in [`ConnectionState::Play`], MC 26.2).
#[derive(Debug, Clone, PartialEq, Eq, PacketMeta)]
pub struct RespawnPacket {
    /// Target dimension and game mode spawn info.
    pub spawn_info: PlayerSpawnInfo,
    /// Bitmask of retained state (`0x01` attributes, `0x02` metadata, `0x03` all).
    pub copy_data: u8,
}

impl RespawnPacket {
    /// Copy neither attributes nor metadata (`0x00`, used on death respawn).
    pub const COPY_NONE: u8 = 0x00;
    /// Copy attributes (`0x01`).
    pub const COPY_ATTRIBUTES: u8 = 0x01;
    /// Copy metadata (`0x02`).
    pub const COPY_METADATA: u8 = 0x02;
    /// Copy both attributes and metadata (`0x03`, used on dimension transfer).
    pub const COPY_ALL: u8 = 0x03;
}

impl PacketPayload for RespawnPacket {
    const PACKET_ID: i32 = 0x52;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for RespawnPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.spawn_info.encode(buf)?;
        self.copy_data.encode(buf)
    }
}

impl Decode for RespawnPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        Ok(Self {
            spawn_info: PlayerSpawnInfo::decode(buf)?,
            copy_data: u8::decode(buf)?,
        })
    }
}

/// Action discriminant inside [`ClientStatusPacket`] (`0x0C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ClientStatusAction {
    /// Respawn after death or exit End credits (`0`).
    PerformRespawn = 0,
    /// Request statistics screen values (`1`).
    RequestStats = 1,
    /// Request gamerule values (`2`, MC 26.2).
    RequestGameruleValues = 2,
}

/// Serverbound `ClientStatusPacket` (`0x0C` in [`ConnectionState::Play`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PacketMeta)]
pub struct ClientStatusPacket {
    /// Requested client status action.
    pub action: ClientStatusAction,
}

impl PacketPayload for ClientStatusPacket {
    const PACKET_ID: i32 = 0x0C;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientStatusPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        write_var_int(buf, self.action as i32);
        Ok(())
    }
}

impl Decode for ClientStatusPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        let action = match read_var_int(buf)? {
            0 => ClientStatusAction::PerformRespawn,
            1 => ClientStatusAction::RequestStats,
            2 => ClientStatusAction::RequestGameruleValues,
            other => {
                return Err(ProtocolError::InvalidDiscriminant {
                    type_name: "ClientStatusAction",
                    value: other,
                });
            }
        };
        Ok(Self { action })
    }
}

/// Serverbound `ClientPlaySettingsPacket` (`0x0E` in [`ConnectionState::Play`],
/// `CommonPacketTypes.SERVERBOUND_CLIENT_INFORMATION`).
#[derive(Debug, Clone, PartialEq, Eq, PacketMeta)]
pub struct ClientPlaySettingsPacket(pub ClientSettingsPacket);

impl From<ClientSettingsPacket> for ClientPlaySettingsPacket {
    fn from(value: ClientSettingsPacket) -> Self {
        Self(value)
    }
}

impl From<ClientPlaySettingsPacket> for ClientSettingsPacket {
    fn from(value: ClientPlaySettingsPacket) -> Self {
        value.0
    }
}

impl PacketPayload for ClientPlaySettingsPacket {
    const PACKET_ID: i32 = 0x0E;
    const STATE: ConnectionState = ConnectionState::Play;
}

impl Encode for ClientPlaySettingsPacket {
    fn encode<B: BufMut>(&self, buf: &mut B) -> Result<(), ProtocolError> {
        self.0.encode(buf)
    }
}

impl Decode for ClientPlaySettingsPacket {
    fn decode<B: Buf>(buf: &mut B) -> Result<Self, ProtocolError> {
        ClientSettingsPacket::decode(buf).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{decode_packet_exact, encode_packet_payload};

    #[test]
    fn join_game_and_chunk_data_roundtrip() {
        let join = JoinGamePacket {
            entity_id: 1,
            is_hardcore: false,
            worlds: vec!["minecraft:overworld".to_owned()],
            max_players: 0,
            view_distance: 8,
            simulation_distance: 8,
            reduced_debug_info: false,
            enable_respawn_screen: true,
            do_limited_crafting: false,
            spawn_info: PlayerSpawnInfo {
                dimension_type: 0,
                world: "minecraft:overworld".to_owned(),
                hashed_seed: 0,
                game_mode: GameMode::Creative,
                previous_game_mode: None,
                is_debug: false,
                is_flat: true,
                death_location: None,
                portal_cooldown: 0,
                sea_level: 63,
            },
            online_mode: true,
            enforces_secure_chat: false,
        };
        let mut b = encode_packet_payload(&join).unwrap();
        assert_eq!(read_var_int(&mut b).unwrap(), 0x31);
        assert_eq!(decode_packet_exact::<JoinGamePacket>(b).unwrap(), join);

        let chunk = ChunkDataPacket {
            chunk_x: -2,
            chunk_z: 3,
            heightmaps: vec![(HeightmapType::MotionBlocking, vec![0_u64; 37])],
            sections_data: vec![0, 0, 0, 0, 0, 0, 0, 0],
            block_entities: Vec::new(),
            light_data: LightData::full_skylight(24),
        };
        let mut b2 = encode_packet_payload(&chunk).unwrap();
        assert_eq!(read_var_int(&mut b2).unwrap(), 0x2D);
        assert_eq!(decode_packet_exact::<ChunkDataPacket>(b2).unwrap(), chunk);

        let border = InitializeWorldBorderPacket {
            x: 0.0,
            z: 0.0,
            old_diameter: 1000.0,
            new_diameter: 500.0,
            speed: 5000,
            portal_teleport_boundary: 29_999_984,
            warning_time: 15,
            warning_blocks: 5,
        };
        let mut b3 = encode_packet_payload(&border).unwrap();
        assert_eq!(read_var_int(&mut b3).unwrap(), 0x2B);
        assert_eq!(
            decode_packet_exact::<InitializeWorldBorderPacket>(b3).unwrap(),
            border
        );

        let time_pkt = SetTimePacket::overworld(12_345, 6_000, 1.0);
        let mut b4 = encode_packet_payload(&time_pkt).unwrap();
        assert_eq!(read_var_int(&mut b4).unwrap(), 0x71);
        assert_eq!(decode_packet_exact::<SetTimePacket>(b4).unwrap(), time_pkt);

        let upd_light = UpdateLightPacket {
            chunk_x: 1,
            chunk_z: -1,
            light_data: LightData::full_skylight(24),
        };
        let mut b5 = encode_packet_payload(&upd_light).unwrap();
        assert_eq!(read_var_int(&mut b5).unwrap(), 0x30);
        assert_eq!(
            decode_packet_exact::<UpdateLightPacket>(b5).unwrap(),
            upd_light
        );

        let respawn = RespawnPacket {
            spawn_info: join.spawn_info.clone(),
            copy_data: RespawnPacket::COPY_NONE,
        };
        let mut b6 = encode_packet_payload(&respawn).unwrap();
        assert_eq!(read_var_int(&mut b6).unwrap(), 0x52);
        assert_eq!(decode_packet_exact::<RespawnPacket>(b6).unwrap(), respawn);

        let cs = ClientStatusPacket {
            action: ClientStatusAction::PerformRespawn,
        };
        let mut b7 = encode_packet_payload(&cs).unwrap();
        assert_eq!(read_var_int(&mut b7).unwrap(), 0x0C);
        assert_eq!(decode_packet_exact::<ClientStatusPacket>(b7).unwrap(), cs);

        // Vanilla 26.2 ClientboundGameEventPacket (`0x26`): u8 event ID (`BeginRaining=1`, `EndRaining=2`) + f32.
        let rain_start = ChangeGameStatePacket {
            reason: GameStateReason::BeginRaining,
            value: 0.0,
        };
        let rain_start_wire = encode_packet_payload(&rain_start).unwrap();
        assert_eq!(rain_start_wire.as_ref(), &[0x26, 0x01, 0, 0, 0, 0]);
        assert_eq!(
            decode_packet_exact::<ChangeGameStatePacket>(rain_start_wire.slice(1..)).unwrap(),
            rain_start
        );

        let rain_stop = ChangeGameStatePacket {
            reason: GameStateReason::EndRaining,
            value: 0.0,
        };
        let rain_stop_wire = encode_packet_payload(&rain_stop).unwrap();
        assert_eq!(rain_stop_wire.as_ref(), &[0x26, 0x02, 0, 0, 0, 0]);
        assert_eq!(
            decode_packet_exact::<ChangeGameStatePacket>(rain_stop_wire.slice(1..)).unwrap(),
            rain_stop
        );

        for raw_reason in 0_u8..=13 {
            let reason = GameStateReason::from_id(raw_reason).unwrap();
            let pkt = ChangeGameStatePacket { reason, value: 1.0 };
            let wire = encode_packet_payload(&pkt).unwrap();
            assert_eq!(wire[1], raw_reason);
            assert_eq!(
                decode_packet_exact::<ChangeGameStatePacket>(wire.slice(1..)).unwrap(),
                pkt
            );
        }

        // Vanilla 26.2 ClientboundPlayerInfoUpdatePacket (`0x46`): all 8 action bits supported.
        let alice = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        let gm_only = PlayerInfoUpdatePacket::update_game_modes([(alice, GameMode::Spectator)]);
        let gm_wire = encode_packet_payload(&gm_only).unwrap();
        assert_eq!(gm_wire[0], 0x46);
        assert_eq!(gm_wire[1], player_info_actions::UPDATE_GAME_MODE);
        assert_eq!(gm_wire[2], 0x01); // 1 entry
        assert_eq!(gm_wire[19], 3); // GameMode::Spectator
        assert_eq!(
            decode_packet_exact::<PlayerInfoUpdatePacket>(gm_wire.slice(1..)).unwrap(),
            gm_only
        );

        let full_entry = PlayerInfoEntry {
            uuid: alice,
            username: "Alice".to_owned(),
            properties: vec![ProfileProperty {
                name: "textures".to_owned(),
                value: "abc".to_owned(),
                signature: Some("sig".to_owned()),
            }],
            chat_session: Some(ChatSessionData {
                session_id: Uuid::from_u128(0xABCD),
                expires_at_millis: 1_750_000_000_000,
                public_key: vec![1, 2, 3, 4],
                key_signature: vec![5, 6, 7],
            }),
            game_mode: GameMode::Adventure,
            listed: true,
            latency: 42,
            display_name: Some(Component::text("[VIP] Alice")),
            list_order: 10,
            show_hat: true,
        };
        let all_actions = player_info_actions::ADD_PLAYER
            | player_info_actions::INITIALIZE_CHAT
            | player_info_actions::UPDATE_GAME_MODE
            | player_info_actions::UPDATE_LISTED
            | player_info_actions::UPDATE_LATENCY
            | player_info_actions::UPDATE_DISPLAY_NAME
            | player_info_actions::UPDATE_LIST_ORDER
            | player_info_actions::UPDATE_HAT;
        let full_info = PlayerInfoUpdatePacket {
            actions: all_actions,
            entries: vec![full_entry],
        };
        let mut full_wire = encode_packet_payload(&full_info).unwrap();
        assert_eq!(read_var_int(&mut full_wire).unwrap(), 0x46);
        assert_eq!(full_wire[0], 0xFF);
        assert_eq!(
            decode_packet_exact::<PlayerInfoUpdatePacket>(full_wire).unwrap(),
            full_info
        );

        let display_only = PlayerInfoUpdatePacket {
            actions: player_info_actions::UPDATE_DISPLAY_NAME,
            entries: vec![PlayerInfoEntry {
                display_name: Some(Component::text("Custom")),
                ..PlayerInfoEntry::for_uuid(alice)
            }],
        };
        let mut disp_wire = encode_packet_payload(&display_only).unwrap();
        assert_eq!(read_var_int(&mut disp_wire).unwrap(), 0x46);
        assert_eq!(disp_wire[0], 0x20);
        assert_eq!(
            decode_packet_exact::<PlayerInfoUpdatePacket>(disp_wire).unwrap(),
            display_only
        );

        let play_settings = ClientPlaySettingsPacket(ClientSettingsPacket {
            locale: "en_us".to_owned(),
            view_distance: 10,
            chat_mode: 0,
            chat_colors: true,
            displayed_skin_parts: 0x7F,
            main_hand: minestom_core::MainHand::Right,
            enable_text_filtering: false,
            allow_server_listings: true,
            particle_setting: 0,
        });
        let ps_wire = encode_packet_payload(&play_settings).unwrap();
        assert_eq!(ps_wire[0], 0x0E);
        assert_eq!(
            decode_packet_exact::<ClientPlaySettingsPacket>(ps_wire.slice(1..)).unwrap(),
            play_settings
        );
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_play_decoders(raw in prop::collection::vec(any::<u8>(), 0..256)) {
            let b = bytes::Bytes::from(raw);
            let _ = decode_packet_exact::<JoinGamePacket>(b.clone());
            let _ = decode_packet_exact::<ChunkDataPacket>(b.clone());
            let _ = decode_packet_exact::<PlayerPositionAndLookPacket>(b.clone());
            let _ = decode_packet_exact::<ClientPlayerPositionAndRotationPacket>(b.clone());
            let _ = decode_packet_exact::<ClientPlayerPositionPacket>(b.clone());
            let _ = decode_packet_exact::<InitializeWorldBorderPacket>(b.clone());
            let _ = decode_packet_exact::<UpdateLightPacket>(b.clone());
            let _ = decode_packet_exact::<WorldBorderLerpSizePacket>(b.clone());
            let _ = decode_packet_exact::<SetTimePacket>(b.clone());
            let _ = decode_packet_exact::<RespawnPacket>(b.clone());
            let _ = decode_packet_exact::<PlayerInfoUpdatePacket>(b.clone());
            let _ = decode_packet_exact::<ChangeGameStatePacket>(b.clone());
            let _ = decode_packet_exact::<ClientStatusPacket>(b);
        }
    }
}
