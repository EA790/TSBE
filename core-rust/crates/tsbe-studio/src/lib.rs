//! TSBE Studio: the authoring toolchain.
//!
//! Seven parts, one crate. Every subsystem is a [`Feature`] like the rest of the
//! engine, so "implemented" is a set of assertions that run rather than a claim
//! in a document. `catalog` holds the 350-item feature list with an explicit
//! status per item, and the `studio` binary reports it.
//!
//! The language split stays as promised: algorithms and state live here in Rust.
//! The TypeScript and Kotlin bridges only marshal; they hold no logic.

// Part 1 — modelling (Blender-inspired)
pub mod addons;
pub mod material;
pub mod mesh;
pub mod midi;
pub mod nodes;
pub mod rig;
pub mod sculpt;
pub mod texture;
pub mod uv;

// Part 2 — scene authoring (Unity-inspired)
pub mod constraints;
pub mod lightprobe;
pub mod mixer;
pub mod prefab;
pub mod scene;
pub mod terrain;
pub mod timeline;
pub mod vscript;

// Part 3 — renderer (Unreal-inspired)
pub mod gi;
pub mod matgraph;
pub mod postfx;
pub mod sequencer;
pub mod vfx;
pub mod virtualgeo;

// Part 4 — Studio UI and level editor
pub mod budget;
pub mod cli;
pub mod collab;
pub mod editor;
pub mod github;
pub mod json;
pub mod navmesh;
pub mod preview;
pub mod profiler;
pub mod settings;
pub mod studio_session;
pub mod terminal;
/// The Rust-owned state behind the Studio workspace pages.
pub mod workbench;

// Part 5 — animation and mocap
pub mod blendtree;
pub mod face;
pub mod ik;
pub mod mocap;
pub mod motion;
pub mod sheet;

// Part 6 — asset pipeline
pub mod atlas;
pub mod audio;
pub mod audio_backends;
pub mod audio_dsp;
pub mod fbx;
pub mod gltfio;
pub mod lodgen;
pub mod objio;
pub mod sculpta;

// Part 7 — gameplay mechanics
pub mod building;
pub mod combat;
pub mod crime;
pub mod farming;
pub mod gp_crafting;
pub mod gp_dialogue;
pub mod gp_economy;
pub mod gp_quests;
pub mod machines;
pub mod parkour;
pub mod relationships;
pub mod reputation;
pub mod skills;
pub mod stealth;

// The 350-item feature registry.
pub mod catalog;

use tsbe_core::feature::Feature;

/// Every Studio subsystem, in part order.
pub fn studio_features() -> Vec<Box<dyn Feature>> {
    vec![
        // Part 1
        Box::new(mesh::MeshFeature),
        Box::new(sculpt::SculptFeature),
        Box::new(uv::UvFeature),
        Box::new(material::MaterialFeature),
        Box::new(texture::TextureFeature),
        Box::new(rig::RigFeature),
        Box::new(nodes::NodesFeature),
        Box::new(addons::AddonsFeature),
        // Part 2
        Box::new(scene::SceneFeature),
        Box::new(prefab::PrefabFeature),
        Box::new(terrain::TerrainFeature),
        Box::new(lightprobe::ProbeFeature),
        Box::new(timeline::TimelineFeature),
        Box::new(vscript::VScriptFeature),
        Box::new(constraints::ConstraintsFeature),
        Box::new(mixer::MixerFeature),
        // Part 3
        Box::new(virtualgeo::VirtualGeoFeature),
        Box::new(gi::GiFeature),
        Box::new(matgraph::MatGraphFeature),
        Box::new(sequencer::SequencerFeature),
        Box::new(vfx::VfxFeature),
        Box::new(postfx::PostFxFeature),
        // Part 4
        Box::new(editor::EditorFeature),
        Box::new(navmesh::NavFeature),
        Box::new(budget::BudgetFeature),
        Box::new(github::GithubFeature),
        Box::new(terminal::TerminalFeature),
        Box::new(profiler::ProfilerFeature),
        Box::new(collab::CollabFeature),
        Box::new(preview::PreviewFeature),
        // Part 5
        Box::new(ik::IkFeature),
        Box::new(blendtree::BlendTreeFeature),
        Box::new(motion::MotionFeature),
        Box::new(mocap::MocapFeature),
        Box::new(face::FaceFeature),
        Box::new(sheet::SheetFeature),
        // Part 6
        Box::new(gltfio::GltfFeature),
        Box::new(objio::ObjFeature),
        Box::new(fbx::FbxFeature),
        Box::new(lodgen::LodFeature),
        Box::new(atlas::AtlasFeature),
        Box::new(audio::AudioAssetFeature),
        Box::new(sculpta::SculptaFeature),
        // Part 7
        Box::new(skills::SkillsFeature),
        Box::new(gp_quests::GpQuestsFeature),
        Box::new(gp_dialogue::GpDialogueFeature),
        Box::new(reputation::ReputationFeature),
        Box::new(crime::CrimeFeature),
        Box::new(gp_economy::GpEconomyFeature),
        Box::new(gp_crafting::GpCraftingFeature),
        Box::new(combat::CombatFeature),
        Box::new(stealth::StealthFeature),
        Box::new(parkour::ParkourFeature),
        Box::new(building::BuildingFeature),
        Box::new(farming::FarmingFeature),
        Box::new(relationships::RelationshipsFeature),
        Box::new(machines::MachinesFeature),
    ]
}
