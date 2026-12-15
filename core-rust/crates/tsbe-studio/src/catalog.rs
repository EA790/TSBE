//! Phase 8 feature registry: 350 rows, 50 per part.
//!
//! Status is a measurement taken from the crate, not a plan:
//!
//!   - `I` implemented - the named module carries a real algorithm and its
//!     `Feature::run` asserts it. `tests/catalog.rs` fails the build if an `I`
//!     row names a module that is still a placeholder.
//!   - `S` scaffolded - the module exists and is wired, but its checks are a
//!     placeholder. It compiles and does nothing useful.
//!   - `D` designed - specification only, no code.
//!
//! Edit the table here, then regenerate the document:
//! `cargo run -p tsbe-studio --bin tsbe -- catalog > _agent_docs/FEATURE_CATALOG.md`.
//! A test compares the file against [`to_markdown`], so the two cannot drift.

/// Implementation state of one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Implemented,
    Scaffolded,
    Designed,
}

impl Status {
    pub fn from_code(code: char) -> Status {
        match code {
            'I' => Status::Implemented,
            'S' => Status::Scaffolded,
            _ => Status::Designed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Implemented => "Implemented",
            Status::Scaffolded => "Scaffolded",
            Status::Designed => "Designed",
        }
    }

    pub fn code(self) -> char {
        match self {
            Status::Implemented => 'I',
            Status::Scaffolded => 'S',
            Status::Designed => 'D',
        }
    }
}

/// One feature row. `module` names the Rust file that carries it, empty for a
/// designed-only row.
pub struct Item {
    pub id: u16,
    pub part: u8,
    pub name: &'static str,
    pub status: Status,
    pub module: &'static str,
}

impl Item {
    pub fn is_implemented(&self) -> bool {
        self.status == Status::Implemented
    }
}

/// The registry: `(id, part, name, status code, module)`.
pub const ITEMS: &[(u16, u8, &str, char, &str)] = &[
    // Part 1 - Modelling (Blender-inspired)
    (1, 1, "Mesh kernel", 'I', "mesh.rs"),
    (2, 1, "Extrude faces", 'I', "mesh.rs"),
    (3, 1, "Bevel faces", 'I', "mesh.rs"),
    (4, 1, "Catmull-Clark subdivide", 'I', "mesh.rs"),
    (5, 1, "Loop cut", 'D', ""),
    (6, 1, "Knife / bisect", 'D', ""),
    (7, 1, "Merge and weld", 'D', ""),
    (8, 1, "Bridge edge loops", 'D', ""),
    (9, 1, "Boolean operations", 'D', ""),
    (10, 1, "Mirror modifier", 'D', ""),
    (11, 1, "Sculpt: draw", 'I', "sculpt.rs"),
    (12, 1, "Sculpt: smooth", 'I', "sculpt.rs"),
    (13, 1, "Sculpt: pinch", 'I', "sculpt.rs"),
    (14, 1, "Sculpt: flatten", 'I', "sculpt.rs"),
    (15, 1, "Sculpt: grab", 'D', ""),
    (16, 1, "Sculpt: symmetry", 'I', "sculpt.rs"),
    (17, 1, "Sculpt: remesh / dynamic topology", 'D', ""),
    (18, 1, "UV: planar projection", 'I', "uv.rs"),
    (19, 1, "UV: cylindrical projection", 'I', "uv.rs"),
    (20, 1, "UV: LSCM unwrap", 'D', ""),
    (21, 1, "UV: island packing", 'I', "uv.rs"),
    (22, 1, "UV: overlap validation", 'I', "uv.rs"),
    (23, 1, "Texture painting", 'I', "texture.rs"),
    (24, 1, "PBR material", 'I', "material.rs"),
    (25, 1, "Material node graph", 'I', "matgraph.rs"),
    (26, 1, "Procedural textures", 'S', "texture.rs"),
    (27, 1, "Viewport renderer", 'D', ""),
    (28, 1, "Offline path trace", 'D', ""),
    (29, 1, "Armature and bones", 'I', "rig.rs"),
    (30, 1, "Skin weights", 'I', "rig.rs"),
    (31, 1, "Weight paint", 'S', "rig.rs"),
    (32, 1, "Geometry nodes", 'I', "nodes.rs"),
    (33, 1, "Geometry fields", 'S', "nodes.rs"),
    (34, 1, "Addon: Spring Bones", 'I', "addons.rs"),
    (35, 1, "Addon: Disarray", 'I', "addons.rs"),
    (36, 1, "Addon: Animax", 'I', "addons.rs"),
    (37, 1, "Addon: Node Wrangler", 'I', "addons.rs"),
    (38, 1, "Addon: Kit Ops", 'I', "addons.rs"),
    (39, 1, "Addon: Simply Cloth", 'I', "addons.rs"),
    (40, 1, "Addon: Lighter", 'I', "addons.rs"),
    (41, 1, "Addon: UV Packmaster", 'I', "addons.rs"),
    (42, 1, "Addon: Mesh Machine", 'I', "addons.rs"),
    (43, 1, "Addon: Curvy 3D", 'I', "addons.rs"),
    (44, 1, "Addon: Machin3Tools", 'I', "addons.rs"),
    (45, 1, "Addon: DecalMachine", 'I', "addons.rs"),
    (46, 1, "Addon: Quick Fur", 'I', "addons.rs"),
    (47, 1, "Addon: HardOps", 'I', "addons.rs"),
    (48, 1, "Addon: BlenderKit", 'I', "addons.rs"),
    (49, 1, "Sculpta import / export", 'I', "sculpta.rs"),
    (50, 1, "Asset library and presets", 'D', ""),

    // Part 2 - Scene authoring (Unity-inspired)
    (51, 2, "Scene graph", 'I', "scene.rs"),
    (52, 2, "Transform hierarchy", 'I', "scene.rs"),
    (53, 2, "Scene view camera and gizmos", 'D', ""),
    (54, 2, "Hierarchy panel operations", 'D', ""),
    (55, 2, "Inspector property model", 'S', "editor.rs"),
    (56, 2, "Selection and multi-edit", 'D', ""),
    (57, 2, "Scene serialisation", 'D', ""),
    (58, 2, "Undo / redo stack", 'D', ""),
    (59, 2, "Prefab asset", 'S', "prefab.rs"),
    (60, 2, "Prefab instance", 'S', "prefab.rs"),
    (61, 2, "Prefab overrides", 'S', "prefab.rs"),
    (62, 2, "Nested prefabs", 'S', "prefab.rs"),
    (63, 2, "Prefab variants", 'D', ""),
    (64, 2, "Terrain heightmap", 'I', "terrain.rs"),
    (65, 2, "Terrain sculpt brushes", 'I', "terrain.rs"),
    (66, 2, "Terrain splat painting", 'I', "terrain.rs"),
    (67, 2, "Foliage placement", 'D', ""),
    (68, 2, "Terrain LOD", 'D', ""),
    (69, 2, "Terrain collider", 'D', ""),
    (70, 2, "Directional light", 'S', "lightprobe.rs"),
    (71, 2, "Point and spot lights", 'D', ""),
    (72, 2, "Light probes (L2 SH)", 'I', "lightprobe.rs"),
    (73, 2, "Reflection probes", 'D', ""),
    (74, 2, "Lightmap baking", 'D', ""),
    (75, 2, "Mixed lighting", 'D', ""),
    (76, 2, "Timeline keyframes", 'I', "timeline.rs"),
    (77, 2, "Curves and tangents", 'I', "timeline.rs"),
    (78, 2, "Event tracks", 'I', "timeline.rs"),
    (79, 2, "Animator state machine", 'S', "blendtree.rs"),
    (80, 2, "Visual scripting graph", 'I', "vscript.rs"),
    (81, 2, "Visual scripting VM", 'I', "vscript.rs"),
    (82, 2, "Script variables", 'I', "vscript.rs"),
    (83, 2, "Script events", 'I', "vscript.rs"),
    (84, 2, "Avatar bone mapping", 'S', "rig.rs"),
    (85, 2, "Humanoid retarget", 'S', "motion.rs"),
    (86, 2, "IK solver", 'I', "ik.rs"),
    (87, 2, "Constraints", 'I', "constraints.rs"),
    (88, 2, "Rigidbody", 'S', "constraints.rs"),
    (89, 2, "Colliders", 'D', ""),
    (90, 2, "Joints", 'I', "constraints.rs"),
    (91, 2, "Raycast queries", 'D', ""),
    (92, 2, "Character controller", 'D', ""),
    (93, 2, "Trigger events", 'D', ""),
    (94, 2, "Audio mixer buses", 'I', "mixer.rs"),
    (95, 2, "Snapshots and ducking", 'I', "mixer.rs"),
    (96, 2, "Spatial audio", 'I', "audio_dsp.rs"),
    (97, 2, "Layers and tags", 'D', ""),
    (98, 2, "Gizmo snapping", 'D', ""),
    (99, 2, "Grid and units", 'D', ""),
    (100, 2, "Project settings", 'I', "editor.rs"),

    // Part 3 - Renderer (Unreal-inspired)
    (101, 3, "Virtualised geometry (cluster LOD)", 'I', "virtualgeo.rs"),
    (102, 3, "Geometry streaming", 'S', "virtualgeo.rs"),
    (103, 3, "Global illumination (probe grid)", 'S', "gi.rs"),
    (104, 3, "Screen-space reflections", 'D', ""),
    (105, 3, "Visual script compiler", 'I', "vscript.rs"),
    (106, 3, "Visual script VM", 'I', "vscript.rs"),
    (107, 3, "Cinematic sequencer", 'I', "sequencer.rs"),
    (108, 3, "Material editor graph", 'I', "matgraph.rs"),
    (109, 3, "Material instances", 'I', "matgraph.rs"),
    (110, 3, "Particle editor", 'S', "vfx.rs"),
    (111, 3, "Particle integration", 'I', "vfx.rs"),
    (112, 3, "Volumetric fog", 'D', ""),
    (113, 3, "Volumetric clouds", 'D', ""),
    (114, 3, "Ray-traced shadows", 'D', ""),
    (115, 3, "Cascaded shadow maps", 'D', ""),
    (116, 3, "Clustered punctual lights", 'D', ""),
    (117, 3, "ACES tone mapping", 'I', "postfx.rs"),
    (118, 3, "Bloom", 'I', "postfx.rs"),
    (119, 3, "Depth of field", 'S', "postfx.rs"),
    (120, 3, "Motion blur", 'S', "postfx.rs"),
    (121, 3, "Colour grading", 'I', "postfx.rs"),
    (122, 3, "SSAO", 'I', "postfx.rs"),
    (123, 3, "Temporal anti-aliasing", 'S', "postfx.rs"),
    (124, 3, "Film grain and vignette", 'S', "postfx.rs"),
    (125, 3, "Sky atmosphere", 'D', ""),
    (126, 3, "Landscape", 'D', ""),
    (127, 3, "World partition", 'D', ""),
    (128, 3, "Level streaming", 'D', ""),
    (129, 3, "HLOD", 'D', ""),
    (130, 3, "Screen-space GI", 'D', ""),
    (131, 3, "Distance-field AO", 'D', ""),
    (132, 3, "Decal system", 'D', ""),
    (133, 3, "Foliage instancing", 'D', ""),
    (134, 3, "Foliage wind", 'D', ""),
    (135, 3, "Subsurface scattering", 'D', ""),
    (136, 3, "Clear-coat material", 'I', "material.rs"),
    (137, 3, "Anisotropic material", 'D', ""),
    (138, 3, "Emissive and IES profiles", 'D', ""),
    (139, 3, "Exposure and eye adaptation", 'S', "postfx.rs"),
    (140, 3, "Stat overlay", 'I', "profiler.rs"),
    (141, 3, "GPU profiler", 'S', "profiler.rs"),
    (142, 3, "Shader permutation cache", 'D', ""),
    (143, 3, "Virtual texturing", 'D', ""),
    (144, 3, "Linear colour workflow", 'I', "postfx.rs"),
    (145, 3, "Render graph", 'D', ""),
    (146, 3, "Async compute queue", 'D', ""),
    (147, 3, "Occlusion culling", 'D', ""),
    (148, 3, "Frustum culling", 'D', ""),
    (149, 3, "Multi-viewport", 'D', ""),
    (150, 3, "Optional heavy-feature toggles", 'I', "editor.rs"),

    // Part 4 - Studio UI and level editor
    (151, 4, "Main menu", 'I', "editor.rs"),
    (152, 4, "Project settings panel", 'I', "editor.rs"),
    (153, 4, "Editor settings panel", 'I', "editor.rs"),
    (154, 4, "Device specs check", 'I', "budget.rs"),
    (155, 4, "Performance budget calculator", 'I', "budget.rs"),
    (156, 4, "In-app terminal", 'I', "terminal.rs"),
    (157, 4, "Console and log", 'I', "terminal.rs"),
    (158, 4, "Localhost browser", 'S', "preview.rs"),
    (159, 4, "Preview (web / app / game)", 'I', "preview.rs"),
    (160, 4, "Multiplayer collaboration", 'I', "collab.rs"),
    (161, 4, "Asset browser", 'I', "atlas.rs"),
    (162, 4, "CPU profiler", 'I', "profiler.rs"),
    (163, 4, "GPU profiler", 'S', "profiler.rs"),
    (164, 4, "Level editor: tilemap", 'S', "editor.rs"),
    (165, 4, "Level editor: terrain", 'S', "editor.rs"),
    (166, 4, "Level editor: foliage", 'D', ""),
    (167, 4, "NavMesh baker", 'I', "navmesh.rs"),
    (168, 4, "Lighting baker", 'D', ""),
    (169, 4, "GitHub OAuth", 'S', "github.rs"),
    (170, 4, "Repository browser", 'S', "github.rs"),
    (171, 4, "Commit", 'S', "github.rs"),
    (172, 4, "Push", 'S', "github.rs"),
    (173, 4, "Pull", 'S', "github.rs"),
    (174, 4, "Branching", 'I', "github.rs"),
    (175, 4, "CLI: create", 'S', "cli"),
    (176, 4, "CLI: build", 'S', "cli"),
    (177, 4, "CLI: export", 'S', "cli"),
    (178, 4, "CLI: run", 'S', "cli"),
    (179, 4, "Dockable panels", 'D', ""),
    (180, 4, "Theme system", 'I', "settings.rs"),
    (181, 4, "Command palette", 'D', ""),
    (182, 4, "Shortcut map", 'I', "settings.rs"),
    (183, 4, "Search everywhere", 'D', ""),
    (184, 4, "Play in editor", 'D', ""),
    (185, 4, "Playtest recording", 'D', ""),
    (186, 4, "Hot reload", 'D', ""),
    (187, 4, "Error reporting", 'S', "terminal.rs"),
    (188, 4, "Autosave and crash recovery", 'D', ""),
    (189, 4, "Asset import watcher", 'D', ""),
    (190, 4, "Dependency graph", 'I', "atlas.rs"),
    (191, 4, "Build pipeline", 'S', "cli"),
    (192, 4, "Packaging targets", 'S', "cli"),
    (193, 4, "Device simulator", 'I', "budget.rs"),
    (194, 4, "Accessibility: keyboard navigation", 'D', ""),
    (195, 4, "Accessibility: screen reader labels", 'D', ""),
    (196, 4, "Accessibility: contrast and scale", 'D', ""),
    (197, 4, "Localisation", 'S', "settings.rs"),
    (198, 4, "Plugin API", 'S', "addons.rs"),
    (199, 4, "Update channel", 'D', ""),
    (200, 4, "Opt-in local telemetry", 'D', ""),

    // Part 5 - Animation and mocap
    (201, 5, "Keyframe animation", 'I', "timeline.rs"),
    (202, 5, "Curve editing", 'S', "timeline.rs"),
    (203, 5, "NLA layers", 'D', ""),
    (204, 5, "Dope sheet", 'D', ""),
    (205, 5, "Motion matching", 'I', "motion.rs"),
    (206, 5, "Motion database", 'I', "motion.rs"),
    (207, 5, "Two-bone IK", 'I', "ik.rs"),
    (208, 5, "FABRIK IK", 'I', "ik.rs"),
    (209, 5, "Full-body IK", 'D', ""),
    (210, 5, "Blend trees", 'I', "blendtree.rs"),
    (211, 5, "Blend space 1D", 'I', "blendtree.rs"),
    (212, 5, "Blend space 2D", 'I', "blendtree.rs"),
    (213, 5, "Animation state machine", 'S', "blendtree.rs"),
    (214, 5, "Root motion", 'D', ""),
    (215, 5, "Retargeting", 'S', "motion.rs"),
    (216, 5, "Facial rig", 'I', "face.rs"),
    (217, 5, "Facial animation clip", 'S', "face.rs"),
    (218, 5, "Viseme lip sync", 'I', "face.rs"),
    (219, 5, "Mocap: video ingest", 'S', "mocap.rs"),
    (220, 5, "Mocap: pose estimation", 'S', "mocap.rs"),
    (221, 5, "Mocap: 2D to 3D lift", 'I', "mocap.rs"),
    (222, 5, "Mocap: retarget to rig", 'I', "mocap.rs"),
    (223, 5, "Mocap: front camera capture", 'S', "mocap.rs"),
    (224, 5, "Mocap: smoothing", 'I', "mocap.rs"),
    (225, 5, "Mocap: foot contact lock", 'S', "mocap.rs"),
    (226, 5, "5-angle character sheet", 'I', "sheet.rs"),
    (227, 5, "Character sheet projection", 'I', "sheet.rs"),
    (228, 5, "Animation events", 'I', "timeline.rs"),
    (229, 5, "Animation compression", 'D', ""),
    (230, 5, "Additive animation", 'D', ""),
    (231, 5, "Layered animation", 'D', ""),
    (232, 5, "Look-at rig", 'S', "ik.rs"),
    (233, 5, "Foot IK", 'I', "ik.rs"),
    (234, 5, "Hand IK", 'S', "ik.rs"),
    (235, 5, "Spine twist distribution", 'D', ""),
    (236, 5, "Cloth simulation (bones)", 'I', "addons.rs"),
    (237, 5, "Spring bones", 'I', "addons.rs"),
    (238, 5, "Ragdoll", 'D', ""),
    (239, 5, "Animation baking", 'D', ""),
    (240, 5, "Timeline scrubbing", 'I', "timeline.rs"),
    (241, 5, "Onion skinning", 'D', ""),
    (242, 5, "Motion warping", 'D', ""),
    (243, 5, "Turn in place", 'D', ""),
    (244, 5, "Stride matching", 'D', ""),
    (245, 5, "Procedural walk cycle", 'S', "motion.rs"),
    (246, 5, "Secondary motion", 'D', ""),
    (247, 5, "Animation mixer", 'S', "blendtree.rs"),
    (248, 5, "Animation LOD", 'D', ""),
    (249, 5, "Animation preview", 'S', "preview.rs"),
    (250, 5, "Animation export (glTF)", 'S', "gltfio.rs"),

    // Part 6 - Asset pipeline
    (251, 6, "glTF import", 'I', "gltfio.rs"),
    (252, 6, "glTF export", 'I', "gltfio.rs"),
    (253, 6, "OBJ import", 'I', "objio.rs"),
    (254, 6, "OBJ export", 'I', "objio.rs"),
    (255, 6, "FBX import", 'I', "fbx.rs"),
    (256, 6, "FBX export", 'I', "fbx.rs"),
    (257, 6, "Texture import (PNG / JPEG / WebP)", 'S', "texture.rs"),
    (258, 6, "Texture compression (BC / ASTC)", 'D', ""),
    (259, 6, "Texture packer (atlas)", 'I', "atlas.rs"),
    (260, 6, "Sprite sheet generator", 'I', "atlas.rs"),
    (261, 6, "LOD generator", 'I', "lodgen.rs"),
    (262, 6, "Mesh decimation (quadric)", 'I', "lodgen.rs"),
    (263, 6, "Vertex cache optimiser", 'I', "lodgen.rs"),
    (264, 6, "Meshlet builder", 'I', "virtualgeo.rs"),
    (265, 6, "Material baking", 'D', ""),
    (266, 6, "Lightmap UV generation", 'D', ""),
    (267, 6, "Audio import (WAV)", 'I', "audio.rs"),
    (268, 6, "Audio mixer (offline)", 'I', "mixer.rs"),
    (269, 6, "Audio encoder (OGG)", 'D', ""),
    (270, 6, "Cubemap conversion", 'D', ""),
    (271, 6, "HDR import", 'S', "texture.rs"),
    (272, 6, "Font atlas generator", 'D', ""),
    (273, 6, "Icon generator", 'S', "atlas.rs"),
    (274, 6, "Asset dependency graph", 'I', "atlas.rs"),
    (275, 6, "Asset GUID database", 'I', "atlas.rs"),
    (276, 6, "Asset reimport", 'D', ""),
    (277, 6, "Asset variants", 'D', ""),
    (278, 6, "Asset bundles", 'D', ""),
    (279, 6, "Content addressing", 'D', ""),
    (280, 6, "Compression (zstd / lz4)", 'D', ""),
    (281, 6, "Archive format", 'D', ""),
    (282, 6, "Streaming manifest", 'D', ""),
    (283, 6, "Asset validation", 'S', "atlas.rs"),
    (284, 6, "Thumbnail generation", 'D', ""),
    (285, 6, "Metadata and preview", 'S', "atlas.rs"),
    (286, 6, "Sculpta export", 'I', "sculpta.rs"),
    (287, 6, "Sculpta import", 'I', "sculpta.rs"),
    (288, 6, "Sculpta material round-trip", 'D', ""),
    (289, 6, "Prefab export", 'S', "prefab.rs"),
    (290, 6, "Scene export", 'I', "gltfio.rs"),
    (291, 6, "Animation export", 'S', "gltfio.rs"),
    (292, 6, "Collision mesh generation", 'D', ""),
    (293, 6, "Lightmap atlas", 'D', ""),
    (294, 6, "Texture channel packing", 'S', "texture.rs"),
    (295, 6, "Normal map generation", 'S', "texture.rs"),
    (296, 6, "AO baker", 'D', ""),
    (297, 6, "Decal atlas", 'D', ""),
    (298, 6, "Foliage mesh merge", 'D', ""),
    (299, 6, "Impostor baker", 'D', ""),
    (300, 6, "Asset import pipeline", 'S', "atlas.rs"),

    // Part 7 - Gameplay mechanics
    (301, 7, "Skill trees", 'I', "skills.rs"),
    (302, 7, "Skill ranks and cost", 'I', "skills.rs"),
    (303, 7, "Skill respec", 'I', "skills.rs"),
    (304, 7, "NPC memory", 'D', ""),
    (305, 7, "Quests", 'I', "gp_quests.rs"),
    (306, 7, "Quest objectives", 'I', "gp_quests.rs"),
    (307, 7, "Dialogue", 'I', "gp_dialogue.rs"),
    (308, 7, "Dialogue conditions", 'I', "gp_dialogue.rs"),
    (309, 7, "Reputation", 'I', "reputation.rs"),
    (310, 7, "Faction relations", 'I', "reputation.rs"),
    (311, 7, "Crime and bounty", 'I', "crime.rs"),
    (312, 7, "Wanted levels", 'I', "crime.rs"),
    (313, 7, "Economy: supply and demand", 'I', "gp_economy.rs"),
    (314, 7, "Trade routes", 'S', "gp_economy.rs"),
    (315, 7, "Inflation", 'S', "gp_economy.rs"),
    (316, 7, "Crafting", 'I', "gp_crafting.rs"),
    (317, 7, "Recipe stations", 'I', "gp_crafting.rs"),
    (318, 7, "Crafting byproducts", 'I', "gp_crafting.rs"),
    (319, 7, "Combat: real-time", 'I', "combat.rs"),
    (320, 7, "Combat: turn-based", 'I', "combat.rs"),
    (321, 7, "Damage and resistance model", 'I', "combat.rs"),
    (322, 7, "Status effects", 'I', "combat.rs"),
    (323, 7, "Stealth detection", 'I', "stealth.rs"),
    (324, 7, "Stealth noise", 'I', "stealth.rs"),
    (325, 7, "Parkour traversal", 'I', "parkour.rs"),
    (326, 7, "Climbing", 'I', "parkour.rs"),
    (327, 7, "Building placement", 'I', "building.rs"),
    (328, 7, "Structural support", 'I', "building.rs"),
    (329, 7, "Farming growth", 'I', "farming.rs"),
    (330, 7, "Seasons", 'I', "farming.rs"),
    (331, 7, "Relationships and affinity", 'I', "relationships.rs"),
    (332, 7, "Jealousy and social memory", 'I', "relationships.rs"),
    (333, 7, "Machines: gears", 'I', "machines.rs"),
    (334, 7, "Belts", 'I', "machines.rs"),
    (335, 7, "Hydraulics", 'I', "machines.rs"),
    (336, 7, "Power grid", 'I', "machines.rs"),
    (337, 7, "Save and load", 'D', ""),
    (338, 7, "Inventory", 'D', ""),
    (339, 7, "Loot tables", 'D', ""),
    (340, 7, "Progression and XP", 'D', ""),
    (341, 7, "Achievements", 'D', ""),
    (342, 7, "Fast travel", 'D', ""),
    (343, 7, "Day and night cycle", 'D', ""),
    (344, 7, "Weather", 'D', ""),
    (345, 7, "NPC schedules", 'D', ""),
    (346, 7, "Spawn director", 'D', ""),
    (347, 7, "Difficulty scaling", 'D', ""),
    (348, 7, "Accessibility gameplay options", 'D', ""),
    (349, 7, "Modding hooks", 'S', "addons.rs"),
    (350, 7, "Tutorial and onboarding", 'D', ""),

];

/// Materialise the compact table into rows.
pub fn items() -> Vec<Item> {
    ITEMS
        .iter()
        .map(|&(id, part, name, status, module)| Item {
            id,
            part,
            name,
            status: Status::from_code(status),
            module,
        })
        .collect()
}

/// Counts in `Implemented, Scaffolded, Designed` order.
pub fn counts() -> [usize; 3] {
    let mut out = [0usize; 3];
    for item in items() {
        match item.status {
            Status::Implemented => out[0] += 1,
            Status::Scaffolded => out[1] += 1,
            Status::Designed => out[2] += 1,
        }
    }
    out
}

/// `(part, implemented, scaffolded, designed)` for each part.
pub fn counts_by_part() -> Vec<(u8, usize, usize, usize)> {
    (1..=7)
        .map(|part| {
            let rows: Vec<Item> = items().into_iter().filter(|i| i.part == part).collect();
            let implemented = rows.iter().filter(|r| r.status == Status::Implemented).count();
            let scaffolded = rows.iter().filter(|r| r.status == Status::Scaffolded).count();
            let designed = rows.iter().filter(|r| r.status == Status::Designed).count();
            (part, implemented, scaffolded, designed)
        })
        .collect()
}

pub fn part_title(part: u8) -> &'static str {
    match part {
        1 => "Modelling (Blender-inspired)",
        2 => "Scene authoring (Unity-inspired)",
        3 => "Renderer (Unreal-inspired)",
        4 => "Studio UI and level editor",
        5 => "Animation and mocap",
        6 => "Asset pipeline",
        7 => "Gameplay mechanics",
        _ => "Unknown",
    }
}

/// Render the catalog as markdown. The checked-in document is this output.
pub fn to_markdown() -> String {
    let rows = items();
    let [implemented, scaffolded, designed] = counts();
    let mut out = String::new();

    out.push_str("# Phase 8 feature catalog\n\n");
    out.push_str("Generated from `crates/tsbe-studio/src/catalog.rs` by `tsbe catalog`. Edit the\n");
    out.push_str("table in that file, not here; a test fails if this document and the code\n");
    out.push_str("disagree.\n\n");
    out.push_str("Status is measured, not planned:\n\n");
    out.push_str("- **Implemented** - a real algorithm in the named module, covered by the\n");
    out.push_str("  assertions that module runs.\n");
    out.push_str("- **Scaffolded** - the module exists and is wired into the engine, but its\n");
    out.push_str("  checks are a placeholder. It compiles and does nothing useful yet.\n");
    out.push_str("- **Designed** - specified in the plan, no code.\n\n");
    out.push_str(&format!(
        "**Totals:** {} implemented, {} scaffolded, {} designed, {} rows.\n\n",
        implemented,
        scaffolded,
        designed,
        rows.len()
    ));

    out.push_str("| Part | Implemented | Scaffolded | Designed | Total |\n|---|---|---|---|---|\n");
    for (part, i, s, d) in counts_by_part() {
        out.push_str(&format!(
            "| {} {} | {} | {} | {} | {} |\n",
            part,
            part_title(part),
            i,
            s,
            d,
            i + s + d
        ));
    }
    out.push('\n');

    for part in 1..=7 {
        out.push_str(&format!("## Part {} - {}\n\n", part, part_title(part)));
        out.push_str("| # | Feature | Status | Module |\n|---|---|---|---|\n");
        for item in rows.iter().filter(|r| r.part == part) {
            let module = if item.module.is_empty() {
                "-".to_string()
            } else {
                format!("`{}`", item.module)
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                item.id,
                item.name,
                item.status.label(),
                module
            ));
        }
        out.push('\n');
    }

    out.push_str("## Reading the numbers\n\n");
    out.push_str("Implemented rows concentrate in the geometry kernel and the gameplay systems,\n");
    out.push_str("because that is where the work went. A Scaffolded row means the interface is in\n");
    out.push_str("place and the behaviour is not; treating it as done is the mistake this table\n");
    out.push_str("exists to prevent.\n");

    out.push_str(&audio_markdown());
    out
}

/// The platform audio APIs, rendered from `audio_backends::BACKENDS`.
///
/// They are not rows in the table above: a `Feature` is engine code, while these
/// are bindings to somebody else's library, and mixing them would inflate the
/// implemented count with rows this build cannot open. Keeping the table
/// separate means the 100 features are listed without being counted as done.
fn audio_markdown() -> String {
    use crate::audio_backends::{self, Status};

    let mut out = String::new();
    out.push_str("\n## Part 6 addendum - audio backends (100)\n\n");
    out.push_str(
        "Forty Android, thirty Linux, thirty Windows APIs. Status follows the rule above, with\n\
         one clarification: **implemented** here means the signal path exists and is tested in\n\
         `audio_dsp.rs` or `midi.rs`; the platform binding is still designed. No row claims that\n\
         a driver was opened. `Scaffolded` means the router can select the API once a binding\n\
         exists. `Designed` means it is named for planning only.\n\n",
    );

    out.push_str("| Platform | Rows | Implemented | Scaffolded | Designed |\n|---|---|---|---|---|\n");
    for platform in audio_backends::Platform::ALL {
        let rows = audio_backends::for_platform(platform);
        let count = |status: Status| rows.iter().filter(|row| row.status == status).count();
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            platform.label(),
            rows.len(),
            count(Status::Impl),
            count(Status::Scaffold),
            count(Status::Design)
        ));
    }
    out.push('\n');

    for platform in audio_backends::Platform::ALL {
        out.push_str(&format!(
            "### {} ({} rows)\n\n",
            platform.label(),
            audio_backends::for_platform(platform).len()
        ));
        out.push_str(
            "| API | Kind | Status | Latency | Ch | Resample | Hotplug | Rust processor |\n\
             |---|---|---|---|---|---|---|---|\n",
        );
        for row in audio_backends::for_platform(platform) {
            out.push_str(&format!(
                "| {} (`{}`) | {} | {} | {} | {} | {} | {} | {} |\n",
                row.name,
                row.id,
                row.kind.label(),
                row.status.label(),
                row.latency.label(),
                row.channels,
                if row.resamples { "yes" } else { "no" },
                if row.hotplug { "yes" } else { "no" },
                row.dsp.map(|name| format!("`{name}`")).unwrap_or_else(|| "-".to_string())
            ));
        }
        out.push('\n');
    }
    out
}
