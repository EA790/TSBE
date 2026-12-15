//! Feature registry for the whole core.
//!
//! The subsystems used to be one crate. Now each backend owns its own crate and
//! this one only decides what "the core" means: physics from Rapier, navigation
//! from Recast plus A*, scene building and AI from `tsbe-core`.
//!
//! The order matters. The bridge and the TypeScript gate both compare key lists
//! element by element, so appending here without updating them fails the parity
//! check rather than silently diverging.

use tsbe_core::feature::{run_feature, Feature, FeatureReport};

/// Number of subsystems the engine registers.
pub const FEATURE_COUNT: usize = 4 + tsbe_features::FEATURE_COUNT;

fn features() -> Vec<Box<dyn Feature>> {
    vec![
        Box::new(tsbe_physics::PhysicsFeature),
        Box::new(tsbe_nav::NavigationFeature),
        Box::new(tsbe_core::render::RenderFeature),
        Box::new(tsbe_core::ai::AiFeature),
        // Ported game/simulation features, in catalog-id order.
        Box::new(tsbe_features::adaptive_ai::AdaptiveAiFeature),
        Box::new(tsbe_features::input::InputFeature),
        Box::new(tsbe_features::camera2d::Camera2dFeature),
        Box::new(tsbe_features::scene_graph::SceneGraphFeature),
        Box::new(tsbe_features::lod::LodFeature),
        Box::new(tsbe_features::assets::AssetsFeature),
        Box::new(tsbe_features::animation::AnimationFeature),
        Box::new(tsbe_features::particles::ParticlesFeature),
        Box::new(tsbe_features::lighting2d::Lighting2dFeature),
        Box::new(tsbe_features::sound::SoundFeature),
        Box::new(tsbe_features::save::SaveFeature),
        Box::new(tsbe_features::time::TimeFeature),
        Box::new(tsbe_features::networking::NetworkingFeature),
        Box::new(tsbe_features::legacy::LegacyFeature),
        Box::new(tsbe_features::codex::CodexFeature),
        Box::new(tsbe_features::mosaic::MosaicFeature),
        Box::new(tsbe_features::quests::QuestsFeature),
        Box::new(tsbe_features::sim_economy::EconomyFeature),
        Box::new(tsbe_features::sim_terrain::TerrainFeature),
        Box::new(tsbe_features::sim_social_memory::SocialMemoryFeature),
        Box::new(tsbe_features::sim_culture::CultureFeature),
        Box::new(tsbe_features::multiverse::MultiverseFeature),
        Box::new(tsbe_features::fog::FogFeature),
        Box::new(tsbe_features::hex::HexFeature),
        Box::new(tsbe_features::iso::IsoFeature),
        Box::new(tsbe_features::tilemap::TilemapFeature),
        Box::new(tsbe_features::sprite_batch::SpriteBatchFeature),
        Box::new(tsbe_features::hud::HudFeature),
        Box::new(tsbe_features::minimap::MinimapFeature),
        Box::new(tsbe_features::dialogue::DialogueFeature),
        Box::new(tsbe_features::quest_log::QuestLogFeature),
        Box::new(tsbe_features::inventory::InventoryFeature),
        Box::new(tsbe_features::crafting::CraftingFeature),
        Box::new(tsbe_features::tech_tree::TechTreeFeature),
        Box::new(tsbe_features::units::UnitsFeature),
        Box::new(tsbe_features::formation::FormationFeature),
        Box::new(tsbe_features::morale::MoraleFeature),
        Box::new(tsbe_features::sim_weather::WeatherFeature),
        Box::new(tsbe_features::sim_daynight::DayNightFeature),
        Box::new(tsbe_features::siege::SiegeFeature),
        Box::new(tsbe_features::sim_diplomacy::DiplomacyFeature),
        Box::new(tsbe_features::sim_trade::TradeFeature),
        Box::new(tsbe_features::sim_espionage::EspionageFeature),
        Box::new(tsbe_features::sim_religion::ReligionFeature),
        Box::new(tsbe_features::sim_succession::SuccessionFeature),
        Box::new(tsbe_features::sim_rebellion::RebellionFeature),
        Box::new(tsbe_features::sim_hero::HeroFeature),
        Box::new(tsbe_features::replay::ReplayFeature),
        Box::new(tsbe_features::camera3d::Camera3dFeature),
        Box::new(tsbe_features::renderer3d::Renderer3dFeature),
        Box::new(tsbe_features::skeletal::SkeletalFeature),
        Box::new(tsbe_features::spatial_audio::SpatialAudioFeature),
        Box::new(tsbe_features::particles3d::Particles3dFeature),
        Box::new(tsbe_features::lighting3d::Lighting3dFeature),
        Box::new(tsbe_features::shadows::ShadowsFeature),
        Box::new(tsbe_features::water::WaterFeature),
        Box::new(tsbe_features::skybox::SkyboxFeature),
        Box::new(tsbe_features::pbr::PbrFeature),
        Box::new(tsbe_features::bloom::BloomFeature),
        Box::new(tsbe_features::lod3d::Lod3dFeature),
        Box::new(tsbe_features::instancing::InstancingFeature),
        Box::new(tsbe_features::frustum_culling::FrustumCullingFeature),
        Box::new(tsbe_features::occlusion_culling::OcclusionCullingFeature),
        Box::new(tsbe_features::gltf::GltfFeature),
        Box::new(tsbe_features::billboard::BillboardFeature),
    ]
}

pub fn run_all() -> Vec<FeatureReport> {
    features()
        .iter()
        .map(|feature| run_feature(feature.as_ref()))
        .collect()
}

/// Stable keys in run order, for a parity assertion against the TS registry.
pub fn feature_keys() -> Vec<&'static str> {
    features().iter().map(|feature| feature.key()).collect()
}

pub fn total_checks() -> usize {
    run_all().iter().map(|report| report.checks).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_subsystem_is_registered_and_passes() {
        let reports = run_all();
        assert_eq!(reports.len(), FEATURE_COUNT);
        for report in &reports {
            assert!(report.ok(), "{} failed: {:?}", report.key, report.failures);
            assert!(report.checks >= 8, "{} has too few checks", report.key);
        }
    }

    #[test]
    fn the_ported_features_join_the_registry_in_catalog_order() {
        // Engine subsystems first, then the ported game features by catalog id.
        // Kept as one list because both bridges compare key order element by
        // element; appending to the registry without updating this fails here.
        assert_eq!(
            feature_keys(),
            vec![
                "physics",
                "navigation",
                "render",
                "ai",
                "adaptive-ai",
                "input",
                "camera2d",
                "scene-graph",
                "lod",
                "assets",
                "animation-sm",
                "particles",
                "lighting2d",
                "sound",
                "save",
                "time",
                "networking",
                "legacy",
                "codex",
                "mosaic",
                "procedural-quests",
                "economy",
                "terrain",
                "social-memory",
                "culture",
                "multiverse",
                "fog",
                "hex",
                "iso",
                "tilemap",
                "sprite-batch",
                "hud",
                "minimap",
                "dialogue",
                "quest-log",
                "inventory",
                "crafting",
                "tech-tree",
                "units",
                "formation",
                "morale",
                "weather",
                "day-night",
                "siege",
                "diplomacy",
                "trade",
                "espionage",
                "religion",
                "succession",
                "rebellion",
                "hero-leveling",
                "battle-replay",
                "camera3d",
                "renderer3d",
                "skeletal",
                "spatial-audio",
                "particles3d",
                "lighting3d",
                "shadows",
                "water",
                "skybox",
                "pbr",
                "bloom",
                "lod",
                "instancing",
                "frustum-culling",
                "occlusion-culling",
                "gltf",
                "billboard",
            ]
        );
    }

    #[test]
    fn the_engine_proves_itself_in_depth() {
        assert!(total_checks() >= 55, "expected a deep assertion set");
    }
}
