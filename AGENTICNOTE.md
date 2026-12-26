# AGENTICNOTE — TSBE and Stories of Empires

**The complete brain of the project, written for migration to a new Google AI Studio workspace.**

This file is self-contained: an AI that reads it (plus the repository) should be able to
continue the work without the old chat history. It covers what TSBE is, what Stories of
Empires is, the roadmap, the non-negotiable rules, which models the owner has assigned to
which work, what is done and what is pending, and how to build and test.

> **How to read the labels.** Every number and capability in this note is tagged so nobody
> turns a wish into a fact:
>
> - **[V]** — **Verified in the repository.** Measured by reading files or running a command
>   in the workspace on 2026-12-26 (or on the date stated).
> - **[O]** — **Owner-stated.** The project owner has said this; it may be true in their
>   head, on their devices, or in a private thread, but it is *not* in this repository yet.
>   Treat it as a requirement to preserve, not as evidence.
> - **[T]** — **Target / planned.** A goal in a roadmap. Not built. Do not describe it as
>   finished.
>
> If a claim in this note has no label, treat it as **[V]**. When you (the next AI) change
> the project, re-measure and update the labels. Never delete a label to make a number look
> better. If the owner gives a figure that conflicts with the repo, record both: "owner
> says X; the repo measures Y."

Snapshot date: **2026-12-26**. Engine repo `EA790/TSBE`, `main` at `29a806e`. Game repo
`EA790/Empire-Ledger` (has pre-existing uncommitted work; not committed by this round).

---

## 0. Orientation in one paragraph

**TSBE** ("The ShutBerry Engine") is a lightweight, open-source, cross-platform game engine
written in five languages under one rule: **Rust owns state and consequences, the host owns
pixels, sound, input, files and platform APIs.** **Stories of Empires** is the historical
narrative-strategy game built on top of it — a deterministic historical world with a
Rust core, a React interface, native packaging for Android/Windows/Linux, and a Canvas 2D
story mode (the "Story Tree") about real historical figures whose choices are sourced
from public-domain texts. The engine lives in `_engine/TSBE/`; the game lives in `src/` and
`data/`. `_engine/TSBE/` is tracked in the game repo and mirrored to its own GitHub repo
(`EA790/TSBE`); the engine is still developed as a separate layer, and the game adopts
engine pieces only when the binding and determinism tests justify it.

Brand slogan: **"If it fits, then continue."** Mascot: an orange cat riding a bicycle whose
frame carries a V12 engine. The engine's public description: *"The Engine That is
lightweight and can be Blender and Unity's son."*

---

# 1. What TSBE is

## 1.1 The core idea [V]

TSBE is the simulation core that Stories of Empires grew into needing, extracted as a
standalone engine. **It owns state and consequences. It does not own pixels, sound, input,
files or platform APIs.** The host application — the TypeScript/Canvas game, a Kotlin
Android app, a Tauri desktop shell, a C++ tool — sends the engine **commands** and receives
**events** and **snapshots**. Everything crossing the boundary is plain, versioned data.

Design rule (quote it to yourself when in doubt): **if a feature needs a canvas, a speaker,
a clock or a file path, it belongs to the host, not the core.**

Goals, as written in `docs/ARCHITECTURE.md`:

- One simulation, identical results on every platform.
- Deterministic under a seed, so a save replays exactly and tests can assert it.
- Content-driven: campaigns, characters, endings and rules live in data, not code.
- A stable FFI surface that does not leak Rust types into host languages.
- Small enough to embed in a mobile app, strict enough to catch bad content early.

Non-goals: rendering, UI layout, animation, audio synthesis; networking, accounts, cloud
saves, telemetry; an editor or asset pipeline beyond schema validation; real-time action
simulation (TSBE's simulation is turn/event driven — the real-time hex battle described in
§2.6 is game code, not the TSBE core).

Three rules the engine README states:

1. **One simulation, same answers everywhere.** Seeds are explicit; a save replays exactly.
2. **Use the language you like.** Rust for the core, C++ for the renderer, C# and Java for
   gameplay, TypeScript for the UI. The boundary is plain data.
3. **No magic.** If something is unfinished, the docs say so. There are no `todo!()` stubs
   pretending to be features.

## 1.2 Architecture by language [V]

| Layer | Language | Location | What it does |
|---|---|---|---|
| **Core / simulation** | Rust | `core-rust/crates/` (11 crates) | Deterministic state, maths, feature contract, physics (Rapier), navigation (Recast + A*), GPU device via wgpu, AI scoring, native UI (egui), Studio workbench, save/load |
| **Renderer** | C++ | `render-cpp/` | PBR (GGX, Smith-Schlick-GGX, Schlick Fresnel, metallic/roughness, ambient), directional key + fill and up to 4 point lights with inverse-square falloff and smooth range cut-off. Software reference rasteriser and an OpenGL 3.2 path draw today; Vulkan 1.3 shaders are compiled to SPIR-V and Khronos headers are vendored, device code not landed |
| **Gameplay** | C# | `gameplay-csharp/` | Rules, combat, economy and the systems games call (`Tsbe.Gameplay`: Ai, Combat, CoreBridge, Diagnostics, NavAgent, Pathfinding, PlayerController, Vec3, World) |
| **Gameplay fallback** | Java | `gameplay-java/` | The same contracts on the JVM (`sh.tsbe.fallback`: AndroidHost, DeviceProfile, FallbackRuntime, FallbackScene, FallbackStore, Log, NativeBridge, SelfTest) plus the JNI bridge used by Android |
| **Studio UI** | React / TypeScript | `engine-shell/` | Editor shell: launcher, menu screen, scene list, inspector, viewport, settings, Studio (`studio.html`), host launch and memory HUD |
| **Native UI** | Rust / egui | `tsbe-native-ui` crate | The same editor in a native window (X11), no webview; on Android the same host via JNI |
| **WASM bridge** | Rust → wasm-bindgen | `tsbe-wasm` crate, built to `engine-shell/wasm/` | The web binding: JS calls Rust in the browser; 61 exports including `studio_wb_*`, `*_tools`, `studio_memory_json` |
| **CLI** | Rust | `tsbe-studio` binary `tsbe` | Headless runs, scene inspection, catalog generation, feature runners |
| **Desktop** | Rust / Tauri | `desktop/` | AppImage, EXE, APK and AAB packaging; system webview, **never Electron** |
| **Build/check tooling** | TypeScript/Bun | `build/` | `run-build.ts` gates: checks, status, plan; version, keystore and target logic |

Binding strategy (`docs/ARCHITECTURE.md` §2): **wasm-bindgen** ships today for the web;
**uniffi** is planned for Kotlin/Swift-style bindings and **cbindgen** for C ABI headers.
`tsbe-native` is the only crate allowed to expose `extern` symbols today; bindings are thin
adapters with no simulation logic and no per-platform defaults, and each ships a smoke test
that loads a fixture save, ticks it and compares a checksum.

### 1.2.1 Renderer in detail [V]

`render-cpp/` (first-party files only, excluding `third_party/`):

- `include/tsbe/`: `camera.hpp`, `framebuffer.hpp`, `gpu.hpp`, `math.hpp`, `mesh.hpp`,
  `pbr.hpp`, `scene.hpp`, `sprite.hpp`
- `src/`: `framebuffer.cpp`, `gpu.cpp`, `sprite.cpp`
- `shaders/`: `scene.vert`, `scene.frag`, `scene.vert.spv`, `scene.frag.spv`,
  `embedded_shaders.hpp` (SPIR-V embedded as C++ arrays)
- `tests/render_tests.cpp` — **158 checks**, including 48 added with the PBR work
- `third_party/vulkan/` — vendored Khronos headers (not counted in line totals)
- `tools/` — shader compilation helpers

README roadmap states Phase 3 (renderer backends) as **In progress**: "The software and
OpenGL paths draw today. The Vulkan backend has its shaders compiled to SPIR-V and Khronos
headers vendored; the device code is landing next. When a GPU path can't run, the engine
says why and falls back to the CPU rasteriser."

### 1.2.2 C# gameplay in detail [V]

`gameplay-csharp/Tsbe.Gameplay/`: `Ai.cs`, `Combat.cs`, `CoreBridge.cs`, `Diagnostics.cs`,
`NavAgent.cs`, `Pathfinding.cs`, `PlayerController.cs`, `Vec3.cs`, `World.cs`, plus
`Tsbe.Gameplay.Tests/Program.cs` — **206 checks**.

### 1.2.3 Java fallback in detail [V]

`gameplay-java/src/main/java/sh/tsbe/fallback/`: `AndroidHost.java`, `DeviceProfile.java`,
`FallbackRuntime.java`, `FallbackScene.java`, `FallbackStore.java`, `Log.java`,
`NativeBridge.java`, `SelfTest.java`, plus `build.sh` and `README.md` — **89 checks**.
`TsbeNativeHostPlugin.java` (Android side) calls `nativeCreate` / `nativeFrame` /
`nativeTouch` from the Rust `jni_bridge` and blits RGBA bytes over the webview.

### 1.2.4 Native UI and host switch [V]

- `editor_settings.json` holds `ui_host` (`webview` | `native`), parsed with aliases and read
  **before a window exists** by `tsbe_native_ui::launch`.
- `tsbe-studio-native` paints a frame headlessly (`--frame out.ppm --size W H`, 900×600 in
  496 ms) or opens the X11 window when the setting asks.
- Tauri shell (`desktop/src/main.rs`) branches to the native UI before creating a webview
  and exposes `open_native_ui` (respawns `current_exe --native-ui`), `save_host_settings`
  (validated, atomic replace) and `process_memory_mb()`.
- The React hand-off lives in `engine-shell/ui-kit/studio/host-launch.ts`
  (`detectEnvironment`, `launchNativeHost`, `parseNativeMemory`, `nativeRamReader`); RAM/HUD
  formatting in `memory.ts` (native RSS → JS heap + wasm heap → wasm heap → dash); the
  viewport HUD renders `FPS · Frame ms · Triangles · RAM MB`, RAM sampled every 2 s.
- Pointer and key rules live in `tsbe-native-ui/src/input.rs` so X11 and Android hit-test
  identically.

## 1.3 Rust workspace: 11 crates [V]

Workspace manifest `core-rust/Cargo.toml`: members listed below; `[workspace.package]`
**version 0.1.0, edition 2021, license MIT, authors ["Empire Ledger"]**, resolver 2.
`rust-toolchain.toml` pins **1.100.1**. (Note: an older tree comment in
`docs/ARCHITECTURE.md` says "edition 2024" — the manifest says 2021; trust the manifest.)

| Crate | Role |
|---|---|
| `tsbe-core` | Bottom of the stack. Feature contract, render scene description (culling, matrix maths), AI scoring, deterministic-state primitives (calendar, seeded RNG, ids, ordered collections) |
| `tsbe-physics` | Rapier world: bodies, stepping, raycasts |
| `tsbe-nav` | Recast navmesh, polygon-graph A*, grid A*. Recast tuning derived from the agent (`cell_size = agent_radius / 3`); `NavConfig` keeps world units and voxel resolution separate |
| `tsbe-gpu` | wgpu pipeline, indexed draw, offscreen readback |
| `tsbe-engine` | Feature registry across all four subsystems |
| `tsbe-features` | Feature packages / app-facing features |
| `tsbe-apps` | App packages — 50 features |
| `tsbe-native` | Background worker thread + C ABI (desktop host); the only crate exporting `extern` symbols |
| `tsbe-wasm` | wasm-bindgen bridge (web) — 61 exports |
| `tsbe-native-ui` | egui native host, X11 window, input rules, JNI bridge, memory readout, host choice |
| `tsbe-studio` | Studio: session, scene, workbench, catalog (350 rows), CLI binary `tsbe` |

Also: `core-rust/scripts/build-wasm.sh` rebuilds `tsbe-wasm` and copies the module into
`engine-shell/wasm/` (it needs the wasm-bindgen CLI, fetched into the dependency cache).

## 1.4 Size: the "104k lines" figure [V]/[O]

The owner's brief says **104k lines**. Here is the measured truth, with both dates:

| Layer | Path | At 2M-roadmap snapshot (2026-12-15) | Today (2026-12-26) |
|---|---|---:|---:|
| Rust engine + studio | `_engine/TSBE/core-rust/crates` | 80,426 | **85,201** (219 files) |
| C++ renderer | `_engine/TSBE/render-cpp` (excluding `third_party/`) | 3,951 | **4,593** (15 files) |
| C# gameplay | `_engine/TSBE/gameplay-csharp` | 2,571 | **2,503** (10 files) |
| Java fallback | `_engine/TSBE/gameplay-java` | 1,254 | **1,163** (8 files) |
| React shell | `engine-shell/` (.ts .tsx .css) | 15,220 | **15,729** (33 files) |
| **Engine total** | | **103,422 verified lines** | **109,189 lines** |

So: **"≈104k lines" is accurate for the 2026-12-15 `ROADMAP_2M.md` snapshot (103,422);
the same measurement today gives 109,189.** Use both: "≈104k at the 2M roadmap snapshot,
~109k today". Never quote 124k, 200k or "over 100k" loosely without the counting rule
below.

**Counting rule** (`_agent_docs/ROADMAP_2M.md`): a line is counted only if it belongs to a
file that compiles, lints clean, and is covered by at least one passing check. Generated
binding glue, vendored dependencies, build output and comment-only files are **not**
counted. When a phase ends, its numbers are re-measured; a phase that fails its checks
does not ship.

Not part of the engine total but useful: the game itself — `src/` 74 files / 22,749 lines
[V], `tests/` 26 files / 3,827 lines [V], `tools/` 24 files / 4,085 lines [V], `data/` 15
JSON files / 53,197 lines [V].

## 1.5 Tests: the "1,300+ tests" figure [V]/[O]

The owner's brief says **1,300+ tests**. What the repo shows:

| Suite | Snapshot (2026-12-15) | Today (2026-12-26) | How verified |
|---|---:|---:|---|
| Rust `#[test]` functions | 471 | **503** declared `#[test]` fns | `rg -c '^\s*#\[test\]'` per crate |
| C++ checks | 158 | 158 | `render-cpp/tests/render_tests.cpp` |
| C# checks | 206 | 206 | `Tsbe.Gameplay.Tests/Program.cs` |
| Java checks | 89 | 89 | `SelfTest.java` / `build.sh` |
| Root workspace Vitest | 333 in 24 files | **351 in 25 files** | `npx vitest run` (game + Studio shell) |
| TSBE-clone Vitest | — | **30 in 3 files** | `tests/host-launch.test.ts`, `tests/studio-copy.test.ts`, `tests/studio-memory.test.ts` |
| **Sum** | **1,257 verified checks** | **≈1,275; ≈1,305 if the clone suite is counted** | |

Rust `#[test]` breakdown today: `tsbe-studio` 332, `tsbe-apps` 51, `tsbe-features` 40,
`tsbe-native-ui` 36, `tsbe-core` 18, `tsbe-nav` 7, `tsbe-wasm` 6, `tsbe-native` 5,
`tsbe-physics` 3, `tsbe-engine` 3, `tsbe-gpu` 2 → **503**.

**Honest framing:** "1,300+" is approximately right *only* when every suite is added
together and the separate engine-clone tests are included; the last fully verified,
single-document snapshot count was **1,257 checks (2026-12-15)**, and today's Rust crates
declare **503** tests against 471 then. Do not claim "1,300+ tests passing in one run"
unless you have actually run all five suites in the new workspace and can show the output.
Say: "≈1,275–1,305 checks across five languages; 1,257 at the last verified snapshot."

## 1.6 Features: "350+ features across 7 parts" [V]

The owner's brief says **350+ features across 7 parts**. The repo has a generated registry:
`_engine/TSBE/core-rust/crates/tsbe-studio/src/catalog.rs`, rendered to
`_agent_docs/FEATURE_CATALOG.md` by
`cargo run -p tsbe-studio --bin tsbe -- catalog`. It contains **exactly 350 rows: 50 per
part across 7 parts** — **159 Implemented (I), 67 Scaffolded (S), 124 Designed (D)**.

`I` means the named module holds a real algorithm and asserts it; `S` means the interface
is wired but the behaviour is not; `D` means specification only. A catalog test fails the
build if an `I` row names a module that still contains placeholder text — the check that
keeps the table from becoming a wish list. So "350+" should be quoted as **"350 catalogued
features: 159 implemented, 67 scaffolded, 124 designed"**; "350+" is not wrong as a round
phrase but the exact number is 350 and the implemented count is the number that matters.

| # | Part | Implemented | Scaffolded | Designed | Total |
|---|---|---:|---:|---:|---:|
| 1 | Modelling (Blender-inspired) | 35 | 3 | 12 | 50 |
| 2 | Scene authoring | 20 | 10 | 20 | 50 |
| 3 | Renderer | 15 | 9 | 26 | 50 |
| 4 | Studio UI | 17 | 18 | 15 | 50 |
| 5 | Animation / mocap | 20 | 14 | 16 | 50 |
| 6 | Asset pipeline | 19 | 10 | 21 | 50 |
| 7 | Gameplay | 33 | 3 | 14 | 50 |
| | **Total** | **159** | **67** | **124** | **350** |

Real highlights from Part 1 (35/50): 15 named modelling addons each with their own
algorithm, geometry nodes, PBR and clear-coat materials, armature/skin weights.

### 1.6.1 The other feature system: feature-runner packages [V]

Do not confuse the **350-row Studio catalog** with the **feature-runner packages** — TSBE
has two feature accounting systems and the README's "230 features" row refers to this one:

| Package | Location | Count | Gate command |
|---|---|---:|---|
| Games | `_engine/TSBE/games/` | 65 Rust features | `bun run run-features.ts` |
| Apps | `_engine/TSBE/apps/` | 50 Rust features | `bun run run-apps.ts` |
| UI/UX | `_engine/TSBE/ui/` | 115 UI/UX features (50 components + 15 menus + 50 interaction features) | `bun run run-ui.ts` |
| Web (TypeScript) | `_engine/TSBE/web/` | 30 (10 web UI + 20 core) | `bun run run-web.ts` |

65 + 50 + 115 = **230** (the README's "230 features"; plus 30 web = **260** total runner
features). A Rust feature is a value, not a claim: each module implements one `AppFeature`
(or `Feature` for games) with `id`, `key`, `name`, `group`, `api`, and a `check(c)` that is a
unit test written as assertions. The runner sorts by id, refuses duplicate ids, and on a
full run refuses gaps, so a missing module shows as `MISSING feature ids: 61` rather than a
quietly smaller green total. In `web/`, `boundary: 'host-api'` marks the four features whose
platform API the host must supply (PWA/service worker, HTTP/fetch, WebSockets,
storage/localStorage-IndexedDB); everything else is a pure function.

## 1.7 Contracts to preserve [V]

- **Feature contract** — `id` (stable, matches the numbered list), `key`, `name`, `group`,
  `api` (public surface), `check(c)`. See §1.6.1.
- **Host contract** — the host sends commands, receives events and snapshots; plain
  versioned data only. No Rust generics, lifetimes, traits or references cross the boundary.
  Errors crossing the boundary are `code`, `message`, optional `context`.
- **Determinism** — seeded RNG with a named stream per system (adding a system cannot shift
  another system's rolls); stable ids; ordered maps/sets; fixed-point/integer arithmetic for
  authoritative values; **no `f32`/`f64` in authoritative saved state** where platforms
  could differ (floats allowed for presentation outside the save). Saves replay exactly.
- **Save format** — versioned; a content bundle id and hash recorded in every save.
- **Content pipeline** — content is supplied and validated, never written from memory by
  the engine; schemas in serde with readable, located errors; cross-reference checks
  (every ending points at a real event, every character exists, every date is in range).
  Planned crate names: `tsbe-content` (compiler/validation) and `tsbe-sim` (calendar, people,
  society, economy, diplomacy, war, narrative, world). They are **planned**, not present.
- **Threading / platform** — background worker thread; desktop shell has a headless
  self-test (`--self-test`) for boxes with no display; `TSBE_TRACE=1` logs each command.
- **Packaging** — AppImage, EXE, APK, AAB via Tauri + `build/run-build.ts`; Android build
  notes in `_agent_docs/ANDROID_BUILD.md`, JNI packaging in `gameplay-java/README.md`.
- **Testing strategy** — checks are commands that were run, not estimates; runner gaps are
  errors; catalog test forbids placeholder-text modules marked `I`.

## 1.8 Where the engine docs live [V]

- `_engine/TSBE/README.md` — overview, screenshot captions, "What's inside" table, 6-phase
  roadmap, build instructions, native host section.
- `_engine/TSBE/docs/ARCHITECTURE.md` (788 lines) — goals, binding strategy, feature
  contract, app features and host boundary, UI/UX packages, web package, crate layout, host
  contract, determinism, save format, content pipeline, threading, packaging, testing
  strategy, milestones, relationship to the game repo, Studio native host and HUD.
- `_agent_docs/ROADMAP_2M.md` — measured layers, phases 1–6, the counting rule, what is
  deliberately not claimed. **Use this as the roadmap source of truth for numbers.**
- `_agent_docs/FEATURE_CATALOG.md` — generated 350-row catalog.
- `_agent_docs/CURRENT_STATE.md` — what was done and verified this round.
- `_agent_docs/TSBE_PLAN.md` — Phases 6–8: build system, fetching layer, skill packs,
  ten portfolio components, brand identity, Phase 8 studio definition.
- `_agent_docs/ANDROID_BUILD.md` — SDK install, APK pipeline, JNI packaging.
- `_engine/TSBE/AGENTS.md`, `SKILL.md`, `PHASE_7_PROMPTS.md` — engine-local agent notes.
- `a7a.md` (repo root) — full dump of the Studio start/menu screen code (StudioApp,
  studio-main, studio.css, Rust label source, device numbers) for refactoring reference.

---

# 2. What Stories of Empires is

## 2.1 Relationship to TSBE [V]

Stories of Empires is the game **built on TSBE**: "a deterministic historical strategy world
with a Rust core, a React interface and native packaging for Android, Windows and Linux."
The game code lives in `src/` (TypeScript, strict; Canvas 2D; design space 1080×1920, all UI
in logical px) with data in `data/` (static imports only, never fetched, all through
`src/data/loader.ts`; `zod` + `nanoid` are the only runtime deps; **no runtime network**).
BCE/CE maths goes through `src/core/histDate.ts` (no year 0); seeded RNG in `src/core/rng.ts`.

Current split of responsibilities:

- **Already rendered/run in the browser by the game's own TS code:** the strategic map,
  city builder, story scenes, hex battles, audio.
- **Provided by TSBE pieces today:** the Studio shell at `/studio.html` (with wasm bridge),
  the native host switch, the catalog/feature runners, the CLI, the PBR renderer
  screenshots, C#/Java gameplay libraries, Tauri packaging pipeline.
- **Adoption rule** (`docs/ARCHITECTURE.md` §11): the existing game remains the reference
  for behaviour and content shape. When a rule moves into TSBE, the TypeScript
  implementation is retired in the same change, not left to drift. `_engine/TSBE/` is
  tracked in the game repo (`Empire-Ledger`) and mirrored to `EA790/TSBE`; engine signing
  material (`keys/`) and generated wasm (`core-rust/pkg/`) stay gitignored.

## 2.2 The roster [V] + one [O] addition

`data/figures.json` (version + figures list) holds **7 figures**:

| id | Name | Title | Born | Birthplace id / region |
|---|---|---|---|---|
| `alexander` | Alexander III | Basileus of Macedon | 356BCE-S2 | pella / macedonia |
| `caesar` | Gaius Julius Caesar | Dictator of Rome | 100BCE-S2 | rome / italia |
| `genghis` | Temujin | Genghis Khan | 1162CE-S1 | onon / mongolia |
| `napoleon` | Napoleon Bonaparte | Emperor of the French | 1769CE-S2 | ajaccio / italia |
| `muhammad_ali` | Muhammad Ali | Pasha of Egypt | 1769CE-S0 | kavala / macedonia |
| `sadat` | Anwar Sadat | President of Egypt | 1918CE-S3 | mit_abu_el_kom / aegyptus |
| `achilles` | Achilles | Achaean Champion | 1250BCE-S1 | phthia / graecia |

The owner's roster names: **Alexander, Napoleon, Muhammad Ali, Caesar, Genghis, Achilles,
Sadat, Ramses I.**

- All seven above are **verified** in `data/figures.json`.
- **Ramses I is [O] — owner-stated / planned addition.** The string "Ramses"/"Ramesses"
  does not appear anywhere in the repository (checked excluding `node_modules`, `dist*`,
  wasm). Add him as a figure when the owner supplies his data (dates, birthplace, region,
  palette); do not invent them.
- Authored story files exist for **three** figures so far: Alexander, Napoleon, Muhammad
  Ali (`data/stories/alexander.json`, `napoleon.json`, `muhammad_ali.json`). The other four
  have roster entries but no `data/stories/*.json` files yet.

## 2.3 The 94 sourced events [V]

| File | Codename | Events | Span | Source entries | Verified flags |
|---|---|---:|---|---:|---|
| `data/stories/alexander.json` | ATG | **32** | −356 → −323 | 1 | 32/32 `true` |
| `data/stories/napoleon.json` | NAP | **33** | (see file) | 4 | 33/33 `true` |
| `data/stories/muhammad_ali.json` | MAH | **29** | (see file) | 1 | 29/29 `true` |
| **Total** | | **94** | | 6 | **94/94** |

Every event carries: `id`, `year`, `season`, `place` (name, lat, lng), `title`, `summary`
(with a verbatim quote from the source), `why`, `choice`, `people`, `war`, `source` (URL),
`verified: true`, `options`. Each story file also has `codename`, `character`, `span`
(`from`/`to`), `note`, `fateNodes`, `sources`, `events`, `mechanics` (a short string).

War events (those whose `war` field is not `None`): Alexander 16, Napoleon 7, Muhammad Ali
13.

Authoring rules (root `AGENTS.md`):

- Never hand-edit facts into the JSON. Generate/patch with `tools/author_alexander.py`,
  `tools/author_muhammad_ali.py`, `tools/append_napoleon_tail.py`.
- Every event carries a verbatim quote from a fetched public-domain source and
  `verified: true`.
- Run `python3 tools/validate_stories.py` after any story edit: it checks ids, chronology,
  coordinates, span and that every event cites a fetched source.
- `tools/story_readme.py` regenerates `data/stories/README-ATG.md`, `README-NAP.md`,
  `README-MAH.md` from the same blocks (ending tables, requirements).
- Note: root `AGENTS.md` refers to `maps/ATG/alexander.json`, `maps/NAP/napoleon.json`,
  `maps/MAH/muhammad_ali.json` as "not yet loaded by the game"; as of this snapshot those
  folders contain only `README.md`, and the live story data is the three files under
  `data/stories/`. Trust `data/stories/` and `src/data/loader.ts`.

## 2.4 Fate Nodes [V]

A **Fate Node** is an event flagged in `fateNodes` as the hinge of a life — the moment where
the story's alternate branches open. The four verified Fate Nodes:

| Figure | Event id | Year | Title | What it is |
|---|---|---:|---|---|
| Alexander | `atg-026` | −326 | **The Mallian Fate Node** | The Mallian wall-leap: the Macedonians enter hostile tribal country along the Hydaspes; Alexander is wounded at the wall |
| Napoleon | `nap-029` | 1815 | **Waterloo** | Wellington's position astride the Nivelles–Brussels and Charleroi–Brussels roads |
| Muhammad Ali | `mah-024` | 1840 | **The Convention of London** | 15 July 1840: the powers sign a convention with the Porte, without France; Mehemet Ali offered the hereditary pashalik of Egypt |
| Muhammad Ali | `mah-026` | 1840 | **Deposed, and still pasha** | 15 September: the sultan declares him deposed; Mehemet Ali answers the consuls |

`fateNodes` arrays: Alexander `["atg-026"]`, Napoleon `["nap-029"]`, Muhammad Ali
`["mah-024", "mah-026"]`.

## 2.5 The Story Tree (DBH-style fan layout) [V]

The story mode is a *Detroit: Become Human*–style branching tree of cards over a timeline,
drawn in Canvas 2D. Geometry is deliberately separated from rendering:

- **`src/game/treeLayout.ts`** — `layoutStoryTree` returns card centres plus bounds;
  `fitTransform` frames the whole life; `focusTransform` sets the opening camera.
  Tests in `tests/treeLayout.test.ts` assert no two cards overlap and that the canon close
  hangs below the last chapter.
- **Layout:** the canon spine sits on the quill at x=0; divergences alternate wings
  (even index right, odd left) and step outward with `FAN_STEP` and down with `FAN_SWEEP`,
  so the silhouette widens from the first choice to the last.
- **Constants that matter:** keep `FAN_NEAR >= 470` (at 380 the first branch card sat only
  20 units off the spine and read as a merged block). Default camera zoom comes from
  `focusTransform` (about **0.74**), never a hard-coded 0.82 — that framed inside the fan
  and the tree looked like one column.
- **Unreached nodes are sealed, not invisible:** fill `rgba(31,43,73,0.94)`, dashed edge
  `rgba(150,170,205,0.36)`. Darker than that and the wings vanish against the tree wash at
  default zoom.
- **Unreached nodes show `?`:** `StoryScene.ts` draws the `?` glyph on unknown/unreached
  nodes (draw calls around lines 955, 985 and 1416 of `src/scenes/StoryScene.ts`). A branch
  beyond the current run is drawn as an unknown card with `?`, not as its title.
- **Ending gates:** story endings gate on **stats, not talent** — a story figure's talent
  is fixed, so a talent gate would be free for everyone; talent/trait gates belong to Free
  Play. Gates live in the story JSON (`requires.stats`) and are written by
  `tools/assign_ending_requirements.py` from each figure's baseline in `profiles.ts`.
  `choose()` refuses a gated branch the run cannot meet; the UI shows
  `LOCKED · NEEDS <stat>` instead of dimming silently.

## 2.6 The Hex War (9×9, real-time, seeded) [V]

- **Field:** `src/scenes/WarScene.ts` uses `FIELD = { cols: 9, rows: 9 }` — the **9×9**
  field the owner describes. (Careful: the pure battle model's `deployBattle(rng, field =
  { cols: 9, rows: 7 })` defaults to 9×7 when called without a field; WarScene passes its
  own 9×9. Both facts are true; state which one you mean.)
- **Geometry:** `src/tactics/hex.ts` — pointy-top **axial** hex coordinates, six neighbour
  offsets, true hex distance (adjacent = one step on the grid, not a straight-line guess).
  The strategic map deliberately does *not* use hexes: it draws real Earth coastlines from
  Natural Earth data. Hexes are for tactical space only (war and city).
- **Battle model:** `src/tactics/battle.ts` — a **real-time tactical battle**: forces become
  units on a hex grid and the outcome is decided by manoeuvre, not a dice roll. Pure
  functions of `(state, dt, seed)`; seeded `Rng`; unit types infantry, cavalry, archers;
  cooldown and morale systems.
- `src/scenes/BattleScene.ts` renders the battle; `WarScene.ts` renders the war field.
- "Seeded" means reproducible: same seed + same inputs → same battle.

## 2.7 Endings [V]/[O]

The owner's brief says **50+ endings per character**. The repo measures:

| Character | Endings total | Divergences | Canon close |
|---|---:|---:|---|
| Alexander | **18** | 17 | "The Fever at Babylon" |
| Napoleon | **18** | 17 | (canon close) |
| Muhammad Ali | **20** | 19 | (canon close) |
| **All** | **56** | **53** | **3** |

Each ending is listed with kind (`alt-history` or canon), the event that gates it, and the
stat requirement in `data/stories/README-ATG.md` / `README-NAP.md` / `README-MAH.md` (e.g.
"| Thebes Unbroken | alt-history | atg-007 (−335) | Happiness 50+ |").

**Honest framing:** "50+ endings per character" is an **owner target [T]/[O]**; the
verified state is **56 endings in total across the three authored characters, 18 / 18 / 20
per character**. Do not write "50+ endings per character" as an accomplished fact. If the
target is real, it needs more authored branches per figure, with stats gates and README
regeneration.

## 2.8 Historical sources [V]/[O]

Sources actually attached to story data (`sources` arrays in `data/stories/*.json`):

| Story | Source title | URL | `fetched` |
|---|---|---|---|
| Alexander | Encyclopaedia Britannica, 11th ed. (1911), 'Alexander the Great' — Wikisource | `en.wikisource.org/wiki/1911_Encyclopædia_Britannica/Alexander_the_Great` | true |
| Napoleon | Encyclopaedia Britannica, 11th ed. (1911), 'Napoleon I.' — Wikisource | `.../Napoleon_I.` | true |
| Napoleon | Encyclopaedia Britannica, 11th ed. (1911), 'Austerlitz' — Wikisource | `.../Austerlitz` | **false** |
| Napoleon | The Story of Napoleon — Wikisource | `en.wikisource.org/wiki/The_Story_of_Napoleon` | **false** |
| Napoleon | Encyclopaedia Britannica, 11th ed. (1911), 'Waterloo Campaign, 1815' — Wikisource | `.../Waterloo_Campaign,_1815` | true |
| Muhammad Ali | Encyclopaedia Britannica, 11th ed. (1911), 'Mehemet Ali' — Wikisource | `.../Mehemet_Ali` | true |

- **1911 Britannica** is the verified backbone of all 94 events (via Wikisource).
- **Plutarch** (Perseus, *Life of Alexander*, trans. Perrin) and **Attalus** (Attalus.org,
  "323 B.C. — events and references") are cited in **`maps/ATG/README.md`** as sources for
  the Alexander material, but **no `data/stories/*.json` `sources` list references Plutarch
  or Attalus yet**. So: "The project's source base includes 1911 Britannica (live in the
  JSON), and Plutarch and Attalus are named in the Alexander map README as the classical
  and chronological references to be drawn on." Do not claim Plutarch/Attalus quotes are in
  the shipped events until they are.
- Two Napoleon source entries are marked `fetched: false` — the events citing 'Austerlitz'
  and 'The Story of Napoleon' rest on sources not yet recorded as fetched. Fetch and
  verify them before calling all Napoleon citations fetched.

## 2.9 Other game systems worth knowing [V]

- **Audio is fully procedural Web Audio.** `src/audio/mix.ts` holds the pure decisions
  (levels, scene routing, bed material); `src/audio/engine.ts` holds the Web Audio graph.
  No audio assets exist, so nothing needs adding to the APK. 3 music beds (menu, map,
  story), 8 SFX; 13 audio tests. Music is scheduled ahead on `AudioContext.currentTime`,
  never frame time. `audio.unlock()` must run from a user gesture; the bed requested before
  the gesture is remembered in `wanted`. A switched-off bus must ramp to a linear **exact
  0** (never `setTargetAtTime`). `audio.probe(ms)` returns peak RMS at master; `audio.debug()`
  reports live gains. Scene music is routed by `bedForScene` in `main.ts` — add new screens
  there.
- **Save slots** exist in `src/game/save.ts`; **founder names** in `src/game/names.ts`
  (the only naming logic: sanitising is idempotent, first and house name required, middle
  optional; `NameScene` keeps one transparent DOM input so Android supplies the real
  keyboard); **talents** are part of the figure/campaign systems.
- **Game palette (in-game):** ink `#0A0907`, gold `#D6B26E`, paper `#14110D`. This is the
  *game's* palette and is intentionally different from the Studio's (see §4).
- **Brand palette (logos/packaging):** cream `#FFF1DC`, ink `#1D2027`, cat orange `#F5893A`,
  stripe `#D96A22`, engine teal `#2E8B84`, steel `#B8C4D2`. Slogan always outside the mark.
  Assets in `brand/svg/`, icons in `_engine/TSBE/desktop/icons/` and
  `android/app/src/main/res/`.
- **Map world:** `data/world.json` is the whole Earth (141 regions, Equal Earth), regenerated
  with `tools/expand_world.py` (needs `~/.venv-geo` and Natural Earth 110m); American
  peoples' dated snapshots are generated by `tools/add_americas.py` and must carry their
  claim after each people's rise. `pickTile` in `src/city/renderer.ts` floors grid coords
  (diamond-corner space).
- **Data files in `data/`:** adjacency, buildings, civs, eras, events, figures,
  historical_borders, materials, places, research, units, world (JSON) + `skills/` +
  `stories/`.

## 2.10 The game's own footprint [V]

`src/` 74 files, 22,749 lines; `tests/` 26 files, 3,827 lines; `tools/` 24 files, 4,085
lines; `data/` 15 JSON files, 53,197 lines. Root `package.json` workspace tests: **351
tests in 25 files** (Vitest), `npx tsc --noEmit` clean, `npm run build` exit 0.

---

# 3. The Roadmap

## 3.1 Phase naming: owner's numbers vs the repo's numbers [V]/[O]

The repo has **two roadmaps that use the same phase numbers for different things**, and the
owner uses a **third numbering (Phase 9–12)** for the next big blocks. There is no "Phase
9–12" label in the repo today; the highest in-repo labels are Phase 7 (prompts file) and
Phase 8 (feature honesty on the game side), with `TSBE_PLAN.md` covering Phases 6–8.
Carry this mapping table into the new workspace and state which numbering you mean:

| Owner's name (the migration brief) | Engine README roadmap (6 phases) | `ROADMAP_2M.md` | State today |
|---|---|---|---|
| **Phase 9 — Vulkan** | Phase 3 — Renderer backends: software reference, OpenGL 3.2, Vulkan 1.3 | Phase 3 — Vulkan backend | **In progress [T]**: software + GL 3.2 draw; Vulkan shaders compiled to SPIR-V, Khronos headers vendored; **"no Vulkan command buffer has been recorded yet"** |
| **Phase 10 — Multiplayer** | Phase 4 — Multiplayer: deterministic lockstep, rollback, transport | Phase 4 — multiplayer | **Planned [T]** |
| **Phase 11 — Advanced AI** | Phase 5 — AI: behaviour trees, utility scoring, navigation queries | Phase 5 — advanced AI and behaviour trees | **Planned [T]** |
| **Phase 12 — Audio/Animation** | Phase 6 — Audio and animation: mixing, skeletal animation, blending | Phase 6 — audio and animation | **Planned [T]** |

Earlier phases, for context: README Phase 1 Core simulation (scene graph, physics, navigation,
230 features) **Done**; Phase 2 PBR and lighting (GGX BRDF, point lights, tone mapping)
**Done**; Phase 3 current. `ROADMAP_2M.md` Phase 1 = player-authored gameplay, Phase 2 = PBR
materials and lighting, then 3–6 as above.

**Rule for writing about these phases:** call them Phase 9/10/11/12 *and* give the repo
mapping in parentheses the first time each appears, e.g. "Phase 9 (Vulkan backend — README
roadmap Phase 3)". That way no future reader thinks the repo lost four phases.

## 3.2 Each pending phase in detail

### Phase 9 (Vulkan) [T]

- **Exists [V]:** `render-cpp/shaders/scene.vert`, `scene.frag`, compiled `scene.vert.spv`,
  `scene.frag.spv`, `embedded_shaders.hpp`; vendored Khronos Vulkan headers under
  `render-cpp/third_party/vulkan/`; `include/tsbe/gpu.hpp` and `src/gpu.cpp` (710 lines)
  hold the GPU abstraction; software rasteriser and OpenGL 3.2 path draw today; PBR maths
  (GGX, Smith-Schlick-GGX, Schlick Fresnel, metallic/roughness, ambient; directional key
  and fill + up to 4 point lights with inverse-square falloff and smooth range cut-off;
  GLSL mirrors the maths) is done and tested (158 C++ checks).
- **Missing [T]:** the actual Vulkan device path — instance/physical device/logical device,
  swapchain, render pass, pipeline creation from the SPIR-V, command buffers, draw
  submission. The docs are explicit: *the device code is landing next* and *no Vulkan
  command buffer has been recorded yet*. Do not claim Vulkan draws frames.
- **Fallback rule:** when a GPU path can't run, the engine says why and falls back to the
  CPU rasteriser.
- **Gate to close the phase:** a headless/offscreen Vulkan frame test that runs where a
  device exists, checks that the software/GL fallbacks still pass on this sandbox, and
  re-measures lines/tests under the counting rule.

### Phase 10 (Multiplayer) [T]

- Deterministic lockstep, rollback and transport, per README. Built on the determinism
  guarantees in §1.7 (named RNG streams, ordered collections, integer authoritative state).
- Nothing implemented in the repo; docs list networking as a core **non-goal** (the host or
  a future layer owns it). Planned only.

### Phase 11 (Advanced AI) [T]

- Behaviour trees, utility scoring, navigation queries (`ROADMAP_2M.md` Phase 5). Today
  `tsbe-core` has AI scoring used by `tsbe-engine`; `tsbe-nav` has Recast navmesh and both
  polygon-graph and grid A*; C# `Ai.cs` and `NavAgent.cs` exist. Behaviour trees and
  utility AI as a full system are planned.

### Phase 12 (Audio/Animation) [T]

- Mixing, skeletal animation, blending. The Studio catalog already has 50 animation/mocap
  rows (20 implemented) and the game has its own procedural Web Audio (§2.9); the engine
  phase itself is planned.

## 3.3 The 2M lines target [T]

- Owner target: **2,000,000 verified lines**.
- Rule (`_agent_docs/ROADMAP_2M.md`): *"the 2M figure stays a direction, not a promise."*
  The plan is written in phases of **roughly 100k verified lines** because that is what can
  be written, compiled and tested at a real quality bar in a stretch of work; phases are in
  dependency order (nothing later is counted until the layer under it is green). At ~100k
  per phase, 2M is about **20 phases**.
- Current measured engine total: ≈109k today / 103,422 at the snapshot — about **one
  twentieth** of the target after six roadmap phases' worth of work. State it that way:
  "2M is the direction; the engine stands at ~109k verified lines."
- The counting rule in §1.4 is the definition of a "verified line"; the doc has a "What is
  deliberately not claimed" section near the end — read it before quoting 2M anywhere.

## 3.4 The Studio: 6 pages [T] with the current reality [V]

The product definition of TSBE Studio is a **six-page workbench**:

1. **Viewport**
2. **Modeling** (the code and catalog spell it **"Modelling"**; the owner brief spells it
   "Modeling" — use the owner's label in UI copy, note the code spelling)
3. **Animation**
4. **Files**
5. **Terminal**
6. **Code Editor**

What exists **today** in the React Studio (the honest delta):

| Page | Rust workbench namespaces in `tsbe-studio` | React UI today |
|---|---|---|
| **Viewport** | driven by wasm session calls; workbench state over `model`/`csg` | **Exists**: the editor centre `<section className="viewport" aria-label="3D viewport">` in `engine-shell/ui-kit/studio/EditorShell.tsx`, raw WebGL2 in `viewport.ts` (one mesh program, one grid program, a courtyard stand-in and an icosphere — **not a scene-graph renderer yet**), `scene3d.ts`, HUD `FPS · Frame ms · Triangles · RAM MB` |
| **Modeling / Modelling** | `model`, `uv`, `sculpt`, `texture`, `material`, `csg` (+ `tiles`, `pixel` for 2D assets) | **No dedicated page**; modelling is reachable through viewport sculpt mode and the dock — the page switcher for it does not exist yet |
| **Animation** | `timeline`, `rig`, `ik`, `mocap` | **No page yet** |
| **Files** | `fs` | **No page yet**; assets show in the dock's Assets tab |
| **Terminal** | `terminal` | **Partially**: BottomDock "Terminal" tab runs `Session::run_command` |
| **Code Editor** | `vscript` | **Partially**: BottomDock "Script" tab sends the same console commands one line at a time (it cannot do anything the terminal cannot) — not a code editor yet |

Current Studio chrome (verified): left rail with **Home**, **Projects**, **Settings**; the
editor has the 3D viewport plus a **BottomDock** with tabs **Console, Assets, Terminal,
Script, Audio, Profiler**. Each dock tab reads Rust: console shows the session log, the asset
browser shows import records, the terminal runs `Session::run_command`, the profiler turns
measured frame samples into percentiles in `profiler::Capture` rather than averaging in
JavaScript. The Studio runs at `/studio.html` (old bench at `/ui.html`).

So the honest sentence is: **"The six-page workbench is the Studio's product definition;
the Rust workbench layer behind all six pages exists (`model, uv, sculpt, texture, material,
timeline, rig, ik, mocap, tiles, pixel, fs, terminal, vscript`, plus `csg`), but the React
page switcher for Modeling, Animation, Files and the full Code Editor is not built yet —
today there is a rail (Home/Projects/Settings) with a viewport and a six-tab bottom dock."**

Studio constraints from `AGENTS.md` that a new workspace must not break:

- The viewport is raw WebGL2 (one mesh program, one grid program) — do not describe it as a
  scene-graph renderer.
- **Do not call `WEBGL_lose_context` in `Viewport.dispose()`** — React StrictMode mounts,
  unmounts and remounts in development; losing the context leaves the second mount
  compiling into a dead context.
- Icosahedron faces are derived from the vertex set by edge length, and faces must be wound
  outward or backface culling peels the sphere; subdivided midpoints sit at radius 1, so
  base vertices must be normalised too.
- `probeGpu()` uses fixed sample counts, never a clock-bounded loop; readings above the
  plausibility ceilings are rejected and the panel says so.
- `audio_backends.rs` lists 100 platform APIs: `I` means the processing path in
  `audio_dsp.rs`/`midi.rs` is real and tested — no driver is loaded, and the UI and catalog
  appendix say so in the same words.
- After changing `tsbe-wasm` or `tsbe-studio`, run
  `sh _engine/TSBE/core-rust/scripts/build-wasm.sh`, which rebuilds and copies the module
  into `engine-shell/wasm`. The current bindings expose 61 functions including `studio_wb_*`,
  `*_tools`, `studio_memory_json`.

---

# 4. The Rules (Non-Negotiables)

These are the owner's rules. They are not style suggestions; a change that breaks one should
be rejected or sent back for confirmation.

## 4.1 No fake code

- No `todo!()` stubs, empty functions, hard-coded fake results, mock data presented as real,
  or screenshots of unbuilt features pretending to be features. The engine README says it
  plainly: *"There are no `todo!()` stubs pretending to be features."*
- "Implemented" means a gate passes, not that code exists. Statuses are **I** (real
  algorithm, asserted), **S** (interface wired, behaviour not), **D** (specification only).
  A catalog test fails the build if an `I` row names a module that still contains
  placeholder text.
- Every number in a doc is measured by a command printed next to it, with a date. If you
  cannot measure it in the new workspace, say "not re-measured here" instead of copying the
  old number as fresh.
- If a figure conflicts with the repo, give the measured value and label the other as
  owner-stated/target (this file does that throughout).
- Never fake a check result. If a toolchain is missing, report what could not be run and
  what the user must verify.

## 4.2 No Electron for the app

TSBE's desktop app is **Tauri** (Rust shell + system webview) with a **native egui host**
(`tsbe-native-ui`, X11) as the alternative — never Electron, never a bundled Chromium. The
Studio's native host switch exists precisely to avoid the webview when the user chooses
"native". Do not introduce Electron, and do not describe Tauri as Electron.

## 4.3 70/20/10 dark UI

Studio surfaces follow a **70 / 20 / 10** split: roughly **70 %** base/background neutrals,
**20 %** surfaces/panels/elevated depth, **10 %** accent (and only for the primary action,
active state, focus or selection). The accent is not decoration; most of the screen is dark
and quiet. The palette is fixed on purpose so the editor looks the same on every platform
and in every screenshot.

## 4.4 Human-looking design

- **Typefaces:** **Inter** for UI text, **JetBrains Mono** for code, ids, numbers and
  terminal output. No display fonts, no novelty faces.
- **Accent:** `#4A9EFF` (hover `#6CB0FF`).
- **Shape:** flat surfaces, **4 px** radii, hairline borders, no gradients, no glassmorphism,
  no glow. Looks like a tool a person sits in for hours, not a landing page.
- **No gold, amber or brown in Studio chrome.** Gold belongs to the *game* (Stories of
  Empires in-game palette `#D6B26E` on `#0A0907`); the Studio is blue-on-graphite. Keep the
  two palettes separate.

**Studio design tokens (use these exact values):**

| Token | Value | Use |
|---|---|---|
| bg | `#0A0A0B` | app background (the 70 %) |
| surface | `#141416` | panels, cards (the 20 %) |
| elevated | `#1E1E22` | popovers, hover rows, modals |
| text | `#FFFFFF` | primary text |
| dim | `#9A9AA5` | secondary text |
| muted | `#6B6B76` | tertiary text, disabled |
| accent | `#4A9EFF` | primary action, focus, active (the 10 %) |
| accent-hover | `#6CB0FF` | accent hover |
| line | `#26262A` | hairline borders |
| line-strong | `#34343A` | emphasised dividers |
| good | `#4ADE80` | success |
| bad | `#F87171` | error, destructive |

## 4.5 Long, specific prompts

The owner writes long, specific prompts and expects work to match them in full. Do not
shorten a request, drop a requirement because it is repetitive, or substitute a generic
solution for the specific one asked for. When a prompt has six numbered parts, the reply
delivers six numbered parts. When a prompt asks for "in detail, no shortening", deliver
detail. Read the whole prompt before starting; list what you will do; then do all of it.

## 4.6 Honest roadmap

- Unbuilt phases are labelled **Planned** or **In progress** with the unfinished piece named
  ("no Vulkan command buffer has been recorded yet"; "device code landing next").
- **2M lines is a direction, not a promise.** Never write "TSBE has 2M lines" or "we will
  hit 2M by <date>".
- Never upgrade "in progress" to "done" without the gate. A phase that fails its checks does
  not ship.
- When reporting, separate **verified here** from **not verified here** (and say why:
  toolchain missing, no display, no NDK, etc.).
- Keep a "What is deliberately not claimed" spirit in every status update.

## 4.7 The user chooses AI and MCPs

- The owner decides which AI models are used for which work (§5) and which MCP servers and
  tools are connected. Do not silently switch models, do not add or recommend MCP servers
  unasked, and do not route around the owner's choice. If a listed model is unavailable in
  the new workspace, say so and ask, or use the closest available option and record the
  substitution — do not pretend it is the assigned model.
- The routing table in §5 is the plan, not a standing mandate: it changes only when the
  owner changes it, and the owner picks the model in whatever selector the workspace offers.

## 4.8 Standing safety and repo rules

- Never print, paste, commit or hard-code secrets, passwords, API keys, keystore passwords
  or private keys anywhere. The release keystore lives at `_engine/TSBE/keys/` (gitignored)
  and is **never** included in commits, notes, chat or docs.
- Never commit: `node_modules`, `dist`, `dist-studio`, `target`, `core-rust/pkg`, `keys/`,
  `*.jks`, `keystore.properties`, `.env*`, build output.
- The root game repo (`Empire-Ledger`) has pre-existing uncommitted changes — do not commit
  it unless the owner asks. TSBE changes go to the `EA790/TSBE` repo (see §7.3).
- Confirm before destructive changes to existing user data (deleting an `.env`, dropping a
  database, deleting the keystore, rewriting user-authored story JSON).
- The release keystore's previous key was backed up when the new key was generated; keep
  those backups so the prior Play signer stays recoverable. Do not delete them.

---

# 5. The Models for the new workspace [O]

The owner's assignment for the new Google AI Studio workspace. This is **not** in the repo;
it is the owner's routing plan, carried here so the next workspace honours it:

| Work | Assigned model | Notes |
|---|---|---|
| **3D, UI, Architecture** | **Carbon / Neon** | Viewport, scene, Studio UI, renderer-facing and architecture/design work |
| **Subagents, MCPs, builds** | **Helium** | Subagent orchestration, MCP tooling, build/packaging runs |
| **Core engine languages: Rust, C++, C#, Java** | **DeepSeek V4.1 Flash 1214** | The core layer: `core-rust/`, `render-cpp/`, `gameplay-csharp/`, `gameplay-java/` |

How to use this table in the new workspace:

- Match the task to the row before starting. A Rust workbench change → DeepSeek V4.1 Flash
  1214; a Studio page redesign → Carbon/Neon; a build pipeline or subagent setup → Helium.
- Mixed tasks: do the core-language edits under the core model and the UI/architecture
  edits under Carbon/Neon, or note explicitly which model is doing what.
- If a named model is unavailable in the target workspace, **the owner chooses the
  fallback**. Say the assigned model is unavailable, state the closest available option, and
  record the substitution in the migration log.
- The user always chooses AI and MCPs (§4.7). Do not edit this table on your own initiative;
  it changes only when the owner says so.

---

# 6. Status

## 6.1 Done — verified in the repo [V]

| Item | Evidence |
|---|---|
| **Rust core** | 11-crate workspace, edition 2021, pinned toolchain 1.100.1, MIT; 85,201 lines; 503 `#[test]` functions; physics (Rapier), nav (Recast + A*), wgpu crate, AI scoring, seeded determinism primitives |
| **PBR** | `render-cpp/include/tsbe/pbr.hpp` + GLSL shader mirror: GGX, Smith-Schlick-GGX, Schlick Fresnel, metallic/roughness, ambient, directional key + fill, up to 4 point lights with inverse-square falloff and smooth range cut-off; 48 new C++ checks (110 → 158); viewport screenshot in `docs/screenshots/viewport.png` rendered by the C++ software path |
| **Native UI** | `tsbe-native-ui` egui host + X11 window + input rules + JNI bridge + memory readout; `ui_host` (`webview` / `native`) switch stored in `editor_settings.json` and resolved before a window exists; Tauri shell respawn `--native-ui`; headless frame (`--frame out.ppm --size W H`, 900×600 in 496 ms); viewport HUD `FPS · Frame ms · Triangles · RAM MB`; JNI `TsbeNativeHostPlugin` |
| **Studio workbench** | Rust `workbench` namespaces (`model, uv, sculpt, texture, material, timeline, rig, ik, mocap, tiles, pixel, fs, terminal, vscript`, `csg`), wasm exports (61 incl. `studio_wb_*`, `*_tools`, `studio_memory_json`), Studio shell at `/studio.html` with rail (Home/Projects/Settings), viewport, BottomDock (Console, Assets, Terminal, Script, Audio, Profiler) |
| **Feature catalog** | 350 rows (159 I / 67 S / 124 D), generated from `catalog.rs`, placeholder-text guard test |
| **Feature runners** | games 65, apps 50, ui 115, web 30 — runner gate commands as in §1.6.1 |
| **C++ / C# / Java layers** | Renderer 4,593 lines / 158 checks; C# 2,503 / 206; Java 1,163 / 89 |
| **React shell** | 15,729 lines / 33 files; root Vitest 351 tests / 25 files; clone Vitest 30 tests / 3 files; `tsc --noEmit` clean; `npm run build` exit 0 |
| **Packaging** | `build/run-build.ts` (check / status / plan) for APK, AAB, AppImage, EXE; `artifacts/tsbe-studio.apk` built and signed with the release key (4,812,900 bytes; key alias `tsbe`, CN=ShutBerry) |
| **Story data** | 94 verified events (32 / 33 / 29), 4 Fate Nodes, 56 endings (18 / 18 / 20), 7 figures, generated READMEs |
| **Game systems** | Hex war (9×9 WarScene, 9×7 `deployBattle` default, seeded, real-time), DBH-style story tree with `?` nodes, stats-gated endings, procedural Web Audio (3 beds, 8 SFX, 13 tests), save slots, founder names |
| **Rust review pass** | Commit `29a806e` "Apply rust-best-practices review to workbench and native UI" (pushed to `EA790/TSBE` main) |

## 6.2 Done — owner-declared, not found in this repo [O]

These appear in the owner's brief as done, but **nothing in the repository mentions them**.
Do not fabricate details; ask the owner for specifics in the new workspace, or find them on
the owner's devices/other repos.

| Item | What the repo search found |
|---|---|
| **OBHome pivot** | The strings "OBHome" / "OB Home" appear nowhere in the repo. Unknown scope — ask the owner what it is (a home-screen/launcher pivot?) and where its code lives. |
| **Debian / Termux** | No Termux or Debian-specific code; the only match is a line in `_agent_docs/ANDROID_BUILD.md` saying "On Debian/Ubuntu with root, `apt install openjdk-21-jdk` is equivalent". The owner reports Debian and Termux support as done; there is no Termux packaging, script or doc in this repo yet. |

Also owner-declared and not in the repo: **Ramses I** on the roster (§2.2) and **"50+
endings per character"** (§2.7).

## 6.3 Pending / not done [T]

| Item | State | What "done" would mean |
|---|---|---|
| **Vulkan draw (Phase 9 / roadmap Phase 3)** | Shaders compiled to SPIR-V, headers vendored, device code not written; no Vulkan command buffer recorded; software + GL 3.2 fallbacks draw | Vulkan device/swapchain/pipeline/command-buffer path that renders a frame where a device exists and falls back with a stated reason where it doesn't |
| **Studio 6 pages** | Viewport exists; Terminal and Script are partial dock tabs; Modeling, Animation, Files, full Code Editor pages missing; Rail has Home/Projects/Settings only | The six-page workbench (Viewport, Modeling, Animation, Files, Terminal, Code Editor) in React, backed by the existing Rust workbench namespaces |
| **Stories migration to TSBE** | Game still runs on its own TypeScript/Canvas stack; the engine is tracked at `_engine/TSBE/` but adopted only when binding and determinism tests justify it; retiring a TS rule happens in the same change that moves it into TSBE | TSBE binding + determinism tests passing, then rules moved into TSBE with the TS implementation retired in the same change; `tsbe-content` and `tsbe-sim` are planned crates, not present |
| **Multiplayer (Phase 10 / roadmap Phase 4)** | Planned; deterministic lockstep, rollback, transport | Not started in code |
| **Advanced AI (Phase 11 / roadmap Phase 5)** | Planned; behaviour trees, utility scoring, navigation queries | Nav (Recast, A*) and scoring exist; behaviour-tree/utility system does not |
| **Audio/Animation (Phase 12 / roadmap Phase 6)** | Planned; mixing, skeletal animation, blending | Game has procedural Web Audio; catalog has 20/50 animation/mocap rows implemented; engine phase not started |
| **Honor 6X Minecraft server** | Owner-declared pending; nothing in the repo mentions "Honor", "6X" or "Minecraft" | Owner's own device/infra task — out of band for this codebase; do not invent config, and do not fabricate progress on it |

## 6.4 Known caveats and environment limits [V]

- **Rust toolchain:** pinned 1.100.1. In the previous workspace the dependency cache was
  wiped by sleep, so Rust tests could not be re-run for this note; the 503 count is from
  static counting of `#[test]` functions, and the last full run before the wipe was
  `tsbe-studio` 327 / `tsbe-native-ui` 36 / `tsbe-wasm` 6 passing. In the new workspace,
  install the pinned toolchain and re-run `cargo test --workspace --locked`.
- **Tauri desktop** cannot be compiled in a bare sandbox (needs WebKitGTK / GTK /
  `glib-2.0` pkg-config); **Android native library** needs the NDK and `cargo-ndk`
  (no `libtsbe_native_ui.so` was built here). The signed APK in `artifacts/` was produced
  earlier with the release keystore.
- **rsvg** is not available in the sandbox, so SVG brand renders cannot be regenerated here.
- **Clippy:** new workbench/native-UI/wasm code is clippy-clean with `--no-deps`; the wider
  `tsbe-studio` / `tsbe-core` crates still carry pre-existing lints (`should_implement_trait`
  in `tsbe-core/src/math.rs` for `add`/`sub`, unused constants in `tsbe-native-ui/theme.rs`,
  many older `tsbe-studio` modules, `bin/tsbe.rs`). Use
  `cargo clippy --locked --no-deps -p <crate> --lib --tests --all-features -- -D warnings -A clippy::should_implement_trait`
  as the working invocation; do not mass-rewrite unrelated files just to silence them.
- **Doc drift to be aware of:** ARCHITECTURE's crate tree comment says edition 2024 (manifest:
  2021); README's "Core … 230 features" counts the feature-runner packages, not the 350-row
  catalog; root `AGENTS.md` still points story authoring at `maps/*/*.json` while the live
  data is `data/stories/*.json`; the README's Phase numbering differs from the owner's
  Phase 9–12 naming.
- **APK / keystore:** `artifacts/tsbe-studio.apk` is signed with the new `tsbe` key; old-key
  backups (`*.previous-20261215-192325.*`) are kept so the previous Play signer remains
  recoverable. Never commit `keys/` or `keystore.properties`.

---

# 7. Working in this repository (appendix)

## 7.1 Key paths

```
<repo root>/                          ← game repo (EA790/Empire-Ledger)
  README.md                           ← game README: brand, palette, Phase 8 honesty, Phase 9 studio
  AGENTS.md                           ← project notes (story authoring, tree geometry, endings, audio, Studio route)
  DECISIONS.md, GITHUB.md, a7a.md     ← decisions, deploy key notes, Studio start/menu code dump
  package.json, vite.config.ts, tsconfig.json
  index.html, engine.html, studio.html, ui.html
  src/                                ← game code (TS, Canvas 2D, 1080×1920 design space)
    core/{histDate.ts, rng.ts}
    data/loader.ts, data/effects.ts, data/json.d.ts
    game/{treeLayout.ts, save.ts, names.ts, ...}
    scenes/{StoryScene.ts, WarScene.ts, BattleScene.ts, NameScene.ts, ...}
    tactics/{hex.ts, battle.ts}
    audio/{mix.ts, engine.ts}
    city/, ui/, ...
  data/                               ← figures.json, stories/{alexander,napoleon,muhammad_ali}.json + README-{ATG,NAP,MAH}.md, world.json, units.json, ...
  maps/{ATG,NAP,MAH}/README.md        ← source notes (Plutarch, Attalus for ATG)
  tools/                              ← author_*.py, validate_stories.py, story_readme.py, assign_ending_requirements.py, expand_world.py, add_americas.py, git-push.sh
  tests/                              ← Vitest (treeLayout.test.ts, audio, ...), 351 tests / 25 files
  engine-shell/                       ← React Studio shell (ui-kit/studio/*.tsx, studio-bridge.ts, wasm/)
  _engine/TSBE/                       ← ENGINE ROOT (tracked in game repo; mirrored to EA790/TSBE)
    AGENTICNOTE.md                    ← this file
    README.md, docs/ARCHITECTURE.md, AGENTS.md, SKILL.md, PHASE_7_PROMPTS.md
    core-rust/{Cargo.toml, rust-toolchain.toml, crates/, scripts/build-wasm.sh}
    render-cpp/{include/tsbe, src, shaders, tests, third_party/vulkan, tools}
    gameplay-csharp/Tsbe.Gameplay{,.Tests}
    gameplay-java/src/main/java/sh/tsbe/fallback, build.sh, README.md
    build/                            ← run-build.ts, version.ts, keystore.ts, targets-types.ts
    games/ apps/ ui/ web/ fetch/ skills/ portfolio/ desktop/ apps/ tools/  (keys/ and core-rust/pkg/ gitignored)
  _agent_docs/                        ← CURRENT_STATE.md, ROADMAP_2M.md, FEATURE_CATALOG.md, TSBE_PLAN.md, ANDROID_BUILD.md
  artifacts/tsbe-studio.apk           ← signed release APK
  brand/svg/, android/, mobile/, public/, uploads/
```

## 7.2 Commands

Game (root workspace; npm lockfile, Node):

```sh
npx tsc --noEmit                 # typecheck — clean
npx vitest run                   # 351 tests / 25 files
npm run build                    # exit 0
python3 tools/validate_stories.py          # after any story edit
python3 tools/story_readme.py              # regenerate data/stories/README-*.md
```

Engine — JavaScript/TypeScript side (Bun):

```sh
cd _engine/TSBE/games && bun run run-features.ts   # 65 Rust features
cd _engine/TSBE/apps  && bun run run-apps.ts       # 50 Rust features
cd _engine/TSBE/ui    && bun run run-ui.ts         # 115 UI/UX features
cd _engine/TSBE/web   && bun run run-web.ts        # 30 TS features
cd _engine/TSBE/build && bun run run-build.ts check   # 19 checks
cd _engine/TSBE/build && bun run run-build.ts status  # per-target readiness
cd _engine/TSBE && npx tsc -p tsconfig.build.json --noEmit
```

Engine — Rust (`core-rust/`):

```sh
cargo test --workspace --locked                     # 503 #[test] fns
cargo test -p tsbe-studio --lib                     # 327 (332 incl. catalog/other targets)
cargo test -p tsbe-native-ui --lib --all-features   # 36
cargo test -p tsbe-wasm --lib                       # 6
cargo clippy --locked --no-deps -p <crate> --lib --tests --all-features -- -D warnings -A clippy::should_implement_trait
cargo run -p tsbe-studio --bin tsbe -- catalog > _agent_docs/FEATURE_CATALOG.md
sh core-rust/scripts/build-wasm.sh                  # rebuild + copy wasm to engine-shell/wasm
```

Rust conventions (Apollo `rust-best-practices`, applied in `29a806e`): no `unwrap`/`expect`
outside tests, `let … else` for diverging matches, `Default` beside `new()`, box large enum
variants, `const` thread-locals, `///` on public items, `clippy -D warnings` on new code.

Other languages: C++ tests via `render-cpp/tests/render_tests.cpp` (158 checks, CMake
project in `render-cpp/CMakeLists.txt`); C# via `dotnet run --project
gameplay-csharp/Tsbe.Gameplay.Tests` (206 checks); Java via `gameplay-java/build.sh` (89
checks). Tauri desktop needs WebKitGTK/GTK; Android needs the NDK (see
`_agent_docs/ANDROID_BUILD.md`).

## 7.3 Repositories and pushing

- **Game repo:** `git@github.com:EA790/Empire-Ledger.git`, branch `main`. Carries the game,
  `engine-shell/`, the Android project and `_engine/TSBE/` (engine tracked since
  2026-12-26). `origin` is configured for SSH; pushing uses the repo-scoped deploy key in
  `.secrets/` through `ssh -F .secrets/ssh_config` (see `tools/git-push.sh`, `GITHUB.md`).
  Commit and push only when the owner asks.
- **Engine repo:** `git@github.com:EA790/TSBE.git`, branch `main` (history: `f0cb3ab`,
  `29a806e`, `e367f8a` = first AGENTICNOTE push). `_engine/TSBE/` is mirrored to a clone of
  this repo and pushed from there; the TSBE repo also carries `engine-shell/`,
  `studio.html`, `tests/` and `docs/screenshots/` at its root. Commit identity
  `Eiad Mosbah <eiada4282@gmail.com>`.
- **This file** (`_engine/TSBE/AGENTICNOTE.md`) is tracked in both repos: under
  `_engine/TSBE/` in the game repo and at the root of `EA790/TSBE`. Update both when it
  changes.
- Never commit `node_modules`, `dist`, `dist-studio`, `target`, `core-rust/pkg`, `keys/`,
  `*.jks`, `keystore.properties`, `.env*` (details in §4.8).

## 7.4 Decisions worth remembering

- Engine root is `_engine/TSBE/`; the game stays in `src/` + `data/`; the engine is
  tracked in the game repo and mirrored to its own repo (`EA790/TSBE`). Signing keys and
  generated wasm stay out of both.
- Story endings gate on **stats**, not talent; gates live in `requires.stats`; UI shows
  `LOCKED · NEEDS <stat>`.
- Tree geometry lives in `treeLayout.ts`, not the scene; default zoom from `focusTransform`
  (~0.74); `FAN_NEAR >= 470`; unreached nodes are sealed (not invisible) and show `?`.
- Audio is 100 % procedural Web Audio; mute ramps to exact 0; scheduling on
  `AudioContext.currentTime`; 3 beds, 8 SFX, 13 tests.
- No audio assets exist anywhere; all sound is synthesised, so nothing needs adding to the APK.
- Studio viewport is raw WebGL2, not a scene-graph renderer; never call
  `WEBGL_lose_context` in `dispose()`.
- The Studio palette (blue `#4A9EFF` on `#0A0A0B`) and the game palette (gold `#D6B26E` on
  `#0A0907`) are separate; never mix gold into Studio chrome.
- Owner's model routing lives in §5 and changes only when the owner says so.

## 7.5 What the next AI should do first in a new workspace

1. Read this file, then `AGENTS.md` (root), `_agent_docs/ROADMAP_2M.md`,
   `_agent_docs/CURRENT_STATE.md`, `_engine/TSBE/docs/ARCHITECTURE.md`, and
   `_engine/TSBE/README.md` — in that order.
2. Install the pinned Rust toolchain (1.100.1) and re-run the §7.2 commands; record what
   passes and what does not in the new workspace. Do not copy the old numbers forward
   without re-measuring; update the labels in this file.
3. Ask the owner only for the things marked [O] that are needed for the next task —
   OBHome pivot details, Debian/Termux state, Ramses I data, the 50+-endings plan, the
   Honor 6X Minecraft server, and whether any assigned model in §5 is unavailable.
4. Pick the next deliverable from §6.3 (Vulkan device path, Studio six-page switcher, or the
   Stories migration) and apply the §4 rules to every change.

---

*End of AGENTICNOTE. Keep this file truthful: when you change the project, update the
numbers, the dates and the labels in the same change.*
