//! Ported game/simulation features.
//!
//! Each module is a direct port of one `games/` package feature: same id, key,
//! group, public surface and assertions. The TypeScript file stays in the tree
//! as the reference specification until the React shell no longer needs to load
//! it, but the Rust implementation is what the feature runner calls.
//!
//! Adding a feature here means registering it in `features()`; the engine and the
//! bridges pick it up automatically.

pub mod adaptive_ai;
pub mod math3d;
pub mod animation;
pub mod assets;
pub mod camera2d;
pub mod codex;
pub mod crafting;
pub mod dialogue;
pub mod fog;
pub mod formation;
pub mod hex;
pub mod input;
pub mod hud;
pub mod inventory;
pub mod iso;
pub mod json;
pub mod camera3d;
pub mod renderer3d;
pub mod skeletal;
pub mod spatial_audio;
pub mod particles3d;
pub mod lighting3d;
pub mod shadows;
pub mod water;
pub mod skybox;
pub mod pbr;
pub mod bloom;
pub mod lod3d;
pub mod instancing;
pub mod frustum_culling;
pub mod occlusion_culling;
pub mod gltf;
pub mod billboard;
pub mod legacy;
pub mod lighting2d;
pub mod lod;
pub mod minimap;
pub mod morale;
pub mod mosaic;
pub mod multiverse;
pub mod networking;
pub mod particles;
pub mod quest_log;
pub mod quests;
pub mod replay;
pub mod rng;
pub mod save;
pub mod siege;
pub mod scene_graph;
pub mod sprite_batch;
pub mod sim_culture;
pub mod sim_daynight;
pub mod sim_diplomacy;
pub mod sim_economy;
pub mod sim_espionage;
pub mod sim_hero;
pub mod sim_rebellion;
pub mod sim_religion;
pub mod sim_social_memory;
pub mod sim_succession;
pub mod sim_terrain;
pub mod sim_trade;
pub mod sim_weather;
pub mod sound;
pub mod tech_tree;
pub mod tilemap;
pub mod time;
pub mod units;

use tsbe_core::feature::Feature;

pub const FEATURE_COUNT: usize = 65;

/// Every ported feature, ordered by catalog id so the bridge's list is stable.
pub fn features() -> Vec<Box<dyn Feature>> {
    vec![
        Box::new(adaptive_ai::AdaptiveAiFeature),
        Box::new(input::InputFeature),
        Box::new(camera2d::Camera2dFeature),
        Box::new(scene_graph::SceneGraphFeature),
        Box::new(lod::LodFeature),
        Box::new(assets::AssetsFeature),
        Box::new(animation::AnimationFeature),
        Box::new(particles::ParticlesFeature),
        Box::new(lighting2d::Lighting2dFeature),
        Box::new(sound::SoundFeature),
        Box::new(save::SaveFeature),
        Box::new(time::TimeFeature),
        Box::new(networking::NetworkingFeature),
        Box::new(legacy::LegacyFeature),
        Box::new(codex::CodexFeature),
        Box::new(mosaic::MosaicFeature),
        Box::new(quests::QuestsFeature),
        Box::new(sim_economy::EconomyFeature),
        Box::new(sim_terrain::TerrainFeature),
        Box::new(sim_social_memory::SocialMemoryFeature),
        Box::new(sim_culture::CultureFeature),
        Box::new(multiverse::MultiverseFeature),
        Box::new(fog::FogFeature),
        Box::new(hex::HexFeature),
        Box::new(iso::IsoFeature),
        Box::new(tilemap::TilemapFeature),
        Box::new(sprite_batch::SpriteBatchFeature),
        Box::new(hud::HudFeature),
        Box::new(minimap::MinimapFeature),
        Box::new(dialogue::DialogueFeature),
        Box::new(quest_log::QuestLogFeature),
        Box::new(inventory::InventoryFeature),
        Box::new(crafting::CraftingFeature),
        Box::new(tech_tree::TechTreeFeature),
        Box::new(units::UnitsFeature),
        Box::new(formation::FormationFeature),
        Box::new(morale::MoraleFeature),
        Box::new(sim_weather::WeatherFeature),
        Box::new(sim_daynight::DayNightFeature),
        Box::new(siege::SiegeFeature),
        Box::new(sim_diplomacy::DiplomacyFeature),
        Box::new(sim_trade::TradeFeature),
        Box::new(sim_espionage::EspionageFeature),
        Box::new(sim_religion::ReligionFeature),
        Box::new(sim_succession::SuccessionFeature),
        Box::new(sim_rebellion::RebellionFeature),
        Box::new(sim_hero::HeroFeature),
        Box::new(replay::ReplayFeature),
        Box::new(camera3d::Camera3dFeature),
        Box::new(renderer3d::Renderer3dFeature),
        Box::new(skeletal::SkeletalFeature),
        Box::new(spatial_audio::SpatialAudioFeature),
        Box::new(particles3d::Particles3dFeature),
        Box::new(lighting3d::Lighting3dFeature),
        Box::new(shadows::ShadowsFeature),
        Box::new(water::WaterFeature),
        Box::new(skybox::SkyboxFeature),
        Box::new(pbr::PbrFeature),
        Box::new(bloom::BloomFeature),
        Box::new(lod3d::Lod3dFeature),
        Box::new(instancing::InstancingFeature),
        Box::new(frustum_culling::FrustumCullingFeature),
        Box::new(occlusion_culling::OcclusionCullingFeature),
        Box::new(gltf::GltfFeature),
        Box::new(billboard::BillboardFeature),
    ]
}

pub fn keys() -> Vec<&'static str> {
    features().iter().map(|feature| feature.key()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsbe_core::feature::run_feature;

    #[test]
    fn every_ported_feature_passes_and_keeps_its_ts_id() {
        let expected = [
            (1, "adaptive-ai", "core"),
            (2, "input", "core"),
            (3, "camera2d", "core"),
            (4, "scene-graph", "core"),
            (5, "lod", "core"),
            (6, "assets", "core"),
            (7, "animation-sm", "core"),
            (8, "particles", "core"),
            (9, "lighting2d", "core"),
            (10, "sound", "core"),
            (11, "save", "core"),
            (12, "time", "core"),
            (13, "networking", "core"),
            (14, "legacy", "core"),
            (15, "codex", "core"),
            (16, "mosaic", "narrative"),
            (17, "procedural-quests", "narrative"),
            (18, "economy", "core"),
            (19, "terrain", "core"),
            (20, "social-memory", "systems"),
            (21, "culture", "systems"),
            (22, "multiverse", "core"),
            (23, "fog", "world"),
            (24, "hex", "world"),
            (25, "iso", "world"),
            (26, "tilemap", "world"),
            (27, "sprite-batch", "core"),
            (28, "hud", "ui"),
            (29, "minimap", "ui"),
            (30, "dialogue", "ui"),
            (31, "quest-log", "ui"),
            (32, "inventory", "ui"),
            (33, "crafting", "ui"),
            (34, "tech-tree", "ui"),
            (35, "units", "battle"),
            (36, "formation", "battle"),
            (37, "morale", "battle"),
            (38, "weather", "systems"),
            (39, "day-night", "systems"),
            (40, "siege", "battle"),
            (41, "diplomacy", "systems"),
            (42, "trade", "systems"),
            (43, "espionage", "systems"),
            (44, "religion", "systems"),
            (45, "succession", "systems"),
            (46, "rebellion", "systems"),
            (47, "hero-leveling", "systems"),
            (48, "battle-replay", "battle"),
            (49, "camera3d", "3d"),
            (50, "renderer3d", "3d"),
            (51, "skeletal", "3d"),
            (52, "spatial-audio", "3d"),
            (53, "particles3d", "3d"),
            (54, "lighting3d", "3d"),
            (55, "shadows", "3d"),
            (56, "water", "3d"),
            (57, "skybox", "3d"),
            (58, "pbr", "3d"),
            (59, "bloom", "3d"),
            (60, "lod", "3d"),
            (61, "instancing", "3d"),
            (62, "frustum-culling", "3d"),
            (63, "occlusion-culling", "3d"),
            (64, "gltf", "3d"),
            (65, "billboard", "3d"),
        ];
        let features = features();
        assert_eq!(features.len(), FEATURE_COUNT);
        for (feature, (id, key, group)) in features.iter().zip(expected) {
            assert_eq!(feature.id(), id);
            assert_eq!(feature.key(), key);
            assert_eq!(feature.group(), group);
            assert!(!feature.api().is_empty());
            let report = run_feature(feature.as_ref());
            assert!(report.ok(), "{} failed: {:?}", report.key, report.failures);
            assert!(report.checks >= 8, "{} has only {} checks", report.key, report.checks);
        }
    }

    #[test]
    fn ids_are_unique_and_ascending() {
        let ids: Vec<u32> = features().iter().map(|feature| feature.id()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(ids, sorted, "features must be ordered and unique by id");
    }
}
