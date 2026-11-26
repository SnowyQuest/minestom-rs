//! UI, HUD, media, scoreboard, teams, bossbar, titles, particles, sounds,
//! resource packs, advancements, recipes, and MC 26.2 dialog packets (protocol 776).

mod bossbar_title;
pub(crate) mod particle_sound;
mod recipe_advancement;
mod scoreboard;

pub use bossbar_title::{
    ActionBarPacket, BossBarAction, BossBarColor, BossBarOverlay, BossBarPacket, ClearTitlesPacket,
    PlayerListHeaderAndFooterPacket, SetTitleSubTitlePacket, SetTitleTextPacket,
    SetTitleTimePacket,
};
pub use particle_sound::{
    ClientResourcePackStatusPacket, ParticleData, ParticleEntry, ParticlePacket,
    ResourcePackPopPacket, ResourcePackPushPacket, ResourcePackStatus, SoundEffectPacket,
    SoundEvent, SoundHolder, SoundSource, StopSoundPacket,
};
pub use recipe_advancement::{
    AdvancementDisplayData, AdvancementEntry, AdvancementFrameType, AdvancementProgressEntry,
    AdvancementsPacket, ClearDialogPacket, DeclareRecipesPacket, DialogHolder, RecipePropertySet,
    ShowDialogPacket, StonecutterRecipeEntry,
};
pub use scoreboard::{
    CollisionRule, DisplayScoreboardPacket, NameTagVisibility, ObjectiveAction,
    ObjectiveRenderType, ResetScorePacket, ScoreboardObjectivePacket, SidebarNumberFormat,
    TeamColor, TeamSettings, TeamsAction, TeamsPacket, UpdateScorePacket,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use minestom_core::Vec3;
    use minestom_item::{ItemStack, Material};
    use minestom_nbt::{NbtCompound, NbtTag};
    use minestom_text::Component;
    use proptest::prelude::*;
    use uuid::Uuid;

    use super::*;
    use crate::{decode_packet_exact, encode_packet_payload, read_var_int};

    #[test]
    #[allow(clippy::too_many_lines)]
    fn ui_media_packets_roundtrip() {
        let boss = BossBarPacket {
            uuid: Uuid::from_u128(99),
            action: BossBarAction::Add {
                title: Component::text("Raid Boss"),
                health: 0.75,
                color: BossBarColor::Purple,
                overlay: BossBarOverlay::Notched10,
                flags: 0x01,
            },
        };
        let mut b = encode_packet_payload(&boss).unwrap();
        assert_eq!(read_var_int(&mut b).unwrap(), 0x09);
        assert_eq!(decode_packet_exact::<BossBarPacket>(b).unwrap(), boss);

        let title = SetTitleTextPacket {
            title: Component::text("Victory"),
        };
        let mut tb = encode_packet_payload(&title).unwrap();
        assert_eq!(read_var_int(&mut tb).unwrap(), 0x72);
        assert_eq!(
            decode_packet_exact::<SetTitleTextPacket>(tb).unwrap(),
            title
        );

        let obj = ScoreboardObjectivePacket {
            objective_name: "sb-1".to_owned(),
            action: ObjectiveAction::Create {
                title: Component::text("Stats"),
                render_type: ObjectiveRenderType::Integer,
                number_format: Some(SidebarNumberFormat::Blank),
            },
        };
        let mut ob = encode_packet_payload(&obj).unwrap();
        assert_eq!(read_var_int(&mut ob).unwrap(), 0x6A);
        assert_eq!(
            decode_packet_exact::<ScoreboardObjectivePacket>(ob).unwrap(),
            obj
        );

        let team = TeamsPacket {
            team_name: "red".to_owned(),
            action: TeamsAction::Create {
                settings: TeamSettings {
                    display_name: Component::text("Red"),
                    prefix: Component::text("[RED] "),
                    suffix: Component::empty(),
                    name_tag_visibility: NameTagVisibility::Always,
                    collision_rule: CollisionRule::Never,
                    color: Some(TeamColor::Red),
                    friendly_flags: 0x02,
                },
                entities: vec!["Alice".to_owned()],
            },
        };
        let mut tmb = encode_packet_payload(&team).unwrap();
        assert_eq!(read_var_int(&mut tmb).unwrap(), 0x6D);
        assert_eq!(decode_packet_exact::<TeamsPacket>(tmb).unwrap(), team);

        let part = ParticlePacket {
            particle_id: 21,
            data: ParticleData::RgbScale {
                rgb: 0xFF_00_55,
                scale: 1.5,
            },
            override_limiter: true,
            long_distance: false,
            position: Vec3::new(1.0, 42.0, -3.0),
            offset: (0.2, 0.4, 0.2),
            max_speed: 0.05,
            particle_count: 12,
        };
        let mut pb = encode_packet_payload(&part).unwrap();
        assert_eq!(read_var_int(&mut pb).unwrap(), 0x2F);
        assert_eq!(decode_packet_exact::<ParticlePacket>(pb).unwrap(), part);

        // ParticleData::Item (ID 54) must use ItemStackTemplate order: `item_id` before `count`.
        let item_part = ParticlePacket {
            particle_id: minestom_data::generated::particles::ITEM,
            data: ParticleData::Item(ItemStack::of(Material::DIAMOND, 3)),
            override_limiter: false,
            long_distance: false,
            position: Vec3::ZERO,
            offset: (0.0, 0.0, 0.0),
            max_speed: 0.0,
            particle_count: 1,
        };
        let mut ip_wire = encode_packet_payload(&item_part).unwrap();
        assert_eq!(read_var_int(&mut ip_wire).unwrap(), 0x2F);
        let ip_body = ip_wire.clone();
        let mut tmpl = bytes::BytesMut::new();
        crate::inventory::encode_item_stack_template(&mut tmpl, &ItemStack::of(Material::DIAMOND, 3))
            .unwrap();
        assert!(
            ip_wire.ends_with(tmpl.as_ref()),
            "ParticleData::Item must encode ItemStackTemplate bytes (`item_id` before `count`)"
        );
        assert_eq!(
            decode_packet_exact::<ParticlePacket>(ip_body).unwrap(),
            item_part
        );

        // DisplayScoreboardPacket (`0x62`) must encode `position` as VarInt (`DisplaySlot`).
        let disp = DisplayScoreboardPacket {
            position: 1,
            score_name: "sb-1".to_owned(),
        };
        let mut dp_wire = encode_packet_payload(&disp).unwrap();
        assert_eq!(read_var_int(&mut dp_wire).unwrap(), 0x62);
        let dp_body = dp_wire.clone();
        assert_eq!(read_var_int(&mut dp_wire).unwrap(), 1);
        assert_eq!(
            decode_packet_exact::<DisplayScoreboardPacket>(dp_body).unwrap(),
            disp
        );

        let snd = SoundEffectPacket::at(
            SoundHolder::Builtin(SoundEvent::ENTITY_PLAYER_LEVELUP.id()),
            SoundSource::Master,
            Vec3::new(4.0, 40.0, 8.0),
            1.0,
            1.2,
            777,
        );
        let mut sb = encode_packet_payload(&snd).unwrap();
        assert_eq!(read_var_int(&mut sb).unwrap(), 0x75);
        assert_eq!(decode_packet_exact::<SoundEffectPacket>(sb).unwrap(), snd);

        let mut props = BTreeMap::new();
        props.insert(
            RecipePropertySet::FurnaceInput.into(),
            vec![Material::DIAMOND.id()],
        );
        let recipes = DeclareRecipesPacket {
            item_properties: props,
            stonecutter_recipes: vec![StonecutterRecipeEntry {
                input_item_ids: vec![Material::COBBLESTONE.id()],
                result: ItemStack::single(Material::STONE),
            }],
        };
        let mut rec_b = encode_packet_payload(&recipes).unwrap();
        assert_eq!(read_var_int(&mut rec_b).unwrap(), 0x85);
        assert_eq!(
            decode_packet_exact::<DeclareRecipesPacket>(rec_b).unwrap(),
            recipes
        );

        // Verify ItemStackTemplate wire order inside DeclareRecipesPacket (`0x85`) & AdvancementsPacket (`0x82`):
        // item_id VarInt MUST precede count VarInt!
        let recipe_golden = DeclareRecipesPacket {
            item_properties: BTreeMap::new(),
            stonecutter_recipes: vec![StonecutterRecipeEntry {
                input_item_ids: vec![Material::COBBLESTONE.id()],
                result: ItemStack::of(Material::STONE, 5),
            }],
        };
        let mut r_wire = encode_packet_payload(&recipe_golden).unwrap();
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 0x85);
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 0); // item_properties len
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 1); // stonecutter_recipes len
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 2); // HolderSet len + 1
        assert_eq!(read_var_int(&mut r_wire).unwrap(), Material::COBBLESTONE.id() as i32);
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 5); // SlotDisplay::ItemStack
        assert_eq!(read_var_int(&mut r_wire).unwrap(), Material::STONE.id() as i32);
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 5); // count AFTER item_id
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 0); // added components
        assert_eq!(read_var_int(&mut r_wire).unwrap(), 0); // removed components
        assert_eq!(r_wire.len(), 0);

        let adv = AdvancementsPacket {
            reset: false,
            advancements: vec![AdvancementEntry {
                key: "minestom:root".to_owned(),
                parent: None,
                display: Some(AdvancementDisplayData {
                    title: Component::text("Hi"),
                    description: Component::empty(),
                    icon: ItemStack::of(Material::DIAMOND, 4),
                    frame_type: AdvancementFrameType::Task,
                    flags: 0x02,
                    background_texture: None,
                    x: 1.0,
                    y: 2.0,
                }),
                requirements: vec![vec!["ok".to_owned()]],
                send_telemetry: false,
            }],
            identifiers_to_remove: Vec::new(),
            progress: Vec::new(),
            show_advancements: true,
        };
        let mut adv_wire = encode_packet_payload(&adv).unwrap();
        assert_eq!(read_var_int(&mut adv_wire).unwrap(), 0x82);
        let decoded_adv = decode_packet_exact::<AdvancementsPacket>(adv_wire).unwrap();
        assert_eq!(decoded_adv, adv);
        // Verify exact byte position of icon ItemStackTemplate (title+desc followed by DIAMOND id then count=4):
        let mut icon_only = bytes::BytesMut::new();
        crate::inventory::encode_item_stack_template(
            &mut icon_only,
            &ItemStack::of(Material::DIAMOND, 4),
        )
        .unwrap();
        let full_bytes = encode_packet_payload(&adv).unwrap();
        assert!(
            full_bytes
                .windows(icon_only.len())
                .any(|w| w == icon_only.as_ref()),
            "AdvancementsPacket must embed ItemStackTemplate bytes (item_id before count)"
        );

        let mut dlg_nbt = NbtCompound::new();
        dlg_nbt.insert("type", NbtTag::String("minecraft:notice".to_owned()));
        let dlg = ShowDialogPacket {
            dialog: DialogHolder::Direct(NbtTag::Compound(dlg_nbt)),
        };
        let mut db = encode_packet_payload(&dlg).unwrap();
        assert_eq!(read_var_int(&mut db).unwrap(), 0x8C);
        assert_eq!(decode_packet_exact::<ShowDialogPacket>(db).unwrap(), dlg);
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_ui_media_decoders(raw in prop::collection::vec(any::<u8>(), 0..256)) {
            let b = bytes::Bytes::from(raw);
            let _ = decode_packet_exact::<BossBarPacket>(b.clone());
            let _ = decode_packet_exact::<ClearTitlesPacket>(b.clone());
            let _ = decode_packet_exact::<ActionBarPacket>(b.clone());
            let _ = decode_packet_exact::<SetTitleSubTitlePacket>(b.clone());
            let _ = decode_packet_exact::<SetTitleTextPacket>(b.clone());
            let _ = decode_packet_exact::<SetTitleTimePacket>(b.clone());
            let _ = decode_packet_exact::<PlayerListHeaderAndFooterPacket>(b.clone());
            let _ = decode_packet_exact::<ScoreboardObjectivePacket>(b.clone());
            let _ = decode_packet_exact::<DisplayScoreboardPacket>(b.clone());
            let _ = decode_packet_exact::<UpdateScorePacket>(b.clone());
            let _ = decode_packet_exact::<ResetScorePacket>(b.clone());
            let _ = decode_packet_exact::<TeamsPacket>(b.clone());
            let _ = decode_packet_exact::<ParticlePacket>(b.clone());
            let _ = decode_packet_exact::<SoundEffectPacket>(b.clone());
            let _ = decode_packet_exact::<StopSoundPacket>(b.clone());
            let _ = decode_packet_exact::<ResourcePackPushPacket>(b.clone());
            let _ = decode_packet_exact::<ResourcePackPopPacket>(b.clone());
            let _ = decode_packet_exact::<ClientResourcePackStatusPacket>(b.clone());
            let _ = decode_packet_exact::<AdvancementsPacket>(b.clone());
            let _ = decode_packet_exact::<DeclareRecipesPacket>(b.clone());
            let _ = decode_packet_exact::<ClearDialogPacket>(b.clone());
            let _ = decode_packet_exact::<ShowDialogPacket>(b);
        }
    }
}
