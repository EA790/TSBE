<p align="center">
  <img src="docs/brand/tsbe-mark-512.png" alt="TSBE monogram" width="160">
</p>

<h1 align="center">TSBE — The Engine That is lightweight and can be Blender and Unity's son.</h1>

<p align="center">
  A cross-platform game engine built on Rust, C++, C#, Java and TypeScript.<br>
  Fast, open source, and designed to be the son of Blender and Unity.
</p>

<p align="center">
  <a href="#build-it">Build</a> ·
  <a href="#whats-inside">Features</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="#license">License</a>
</p>

---

## Why we built TSBE

We built TSBE because Unity is heavy, Unreal is complex, and Godot is still
evolving. We wanted an engine that's lightweight, fast, and doesn't force one
language on you.

So we started from the part we kept rewriting: the simulation. TSBE owns state
and consequences — scenes, lights, physics, AI, saves. It doesn't own pixels,
sound, input or files; the host app does. That split is why the same core runs
in a browser, a desktop window and an Android app.

Three rules we hold to:

- **One simulation, same answers everywhere.** Seeds are explicit, so a save
  replays exactly and a test can assert it.
- **Use the language you like.** Rust for the core, C++ for the renderer, C# and
  Java for gameplay, TypeScript for the UI. The boundary is plain data.
- **No magic.** If something is unfinished, the docs say so. There are no
  `todo!()` stubs pretending to be features.

## Screenshots

**Studio UI** — the React shell driving the engine: launcher, scene list,
inspector and a Play button.

![TSBE Studio launcher](docs/screenshots/studio.png)

**Viewport** — rendered by the C++ software path in this repo. Four spheres
running from matte to rough to polished metal, plus a box and a cylinder, lit by
a key, a fill and one warm point light.

![PBR material showcase rendered by the engine](docs/screenshots/viewport.png)

The third shot we owe you is the native desktop window (Rust + egui). It runs on
X11, and the machine that built this repo has no display, so there's no honest
screenshot to show yet. Run `cargo run -p tsbe-native-ui --bin tsbe-studio-native`
on a Linux desktop and you'll get the same panels in a native frame.

## What's inside

| Piece | Language | What it does |
|---|---|---|
| Core | Rust | Scene graph, physics (Rapier), navigation (Recast), AI, save/load, 230 features |
| Renderer | C++ | PBR with GGX, Smith-Schlick-GGX and Schlick Fresnel. Software reference rasteriser, plus OpenGL 3.2 and Vulkan 1.3 paths |
| Gameplay | C# | Rules, combat, economy and the systems games actually call |
| Gameplay fallback | Java | Same contracts on the JVM, plus the JNI bridge for Android |
| Studio UI | React / TypeScript | Editor shell in `engine-shell/`: launcher, scene list, inspector, viewport, settings |
| Native UI | Rust / egui | The same editor in a native window, no webview |
| CLI | Rust | Headless runs, scene inspection, and the feature runners |
| Desktop | Rust / Tauri | AppImage, EXE, APK and AAB packaging |

The long-form design notes — message contracts, determinism rules, feature
catalog — are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

The palette is fixed on purpose — `#0A0A0B` background, `#141416` surfaces,
`#4A9EFF` accent, Inter and JetBrains Mono — so the editor looks the same on
every platform and in every screenshot.

## Roadmap

Six phases, each one built and tested before the next starts.

| Phase | Scope | State |
|---|---|---|
| 1 | Core simulation: scene graph, physics, navigation, 230 features | Done |
| 2 | PBR and lighting: GGX BRDF, point lights, tone mapping | Done |
| 3 | Renderer backends: software reference, OpenGL 3.2, Vulkan 1.3 | In progress |
| 4 | Multiplayer: deterministic lockstep, rollback, transport | Planned |
| 5 | AI: behaviour trees, utility scoring, navigation queries | Planned |
| 6 | Audio and animation: mixing, skeletal animation, blending | Planned |

Phase 3 is the current one. The software and OpenGL paths draw today. The Vulkan
backend has its shaders compiled to SPIR-V and Khronos headers vendored; the
device code is landing next. When a GPU path can't run, the engine says why and
falls back to the CPU rasteriser instead of failing silently.

## Build it

You need Rust stable, a C++20 compiler, the .NET SDK, JDK 21 and Node 20+ for
the editor. Pick the parts you want — nothing here requires all of them.

**Editor — React shell (npm)**

```bash
npm install
npm run dev        # http://localhost:3000/studio.html
npm run build      # type-check, then bundle to dist/
npm run test
```

Three pages are served from the same shell: `studio.html` is the Studio,
`engine.html` is the engine surface and `ui.html` is the UI bench. `npm run
build` type-checks with `tsc --noEmit` and writes `dist/`. The wasm core is
committed under `engine-shell/wasm/`, so a fresh clone builds the editor
without the Rust wasm toolchain; run `npm run build:wasm` when you change the
core. For the Capacitor package, `npm run build:studio` writes `dist-studio/`.

**Rust core, CLI and native UI**

```bash
cd core-rust
cargo build --release
cargo test --workspace
```

**C++ renderer**

```bash
cd render-cpp
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build
./build/tsbe_render_tests
```

No cmake? One line works too:

```bash
g++ -std=c++20 -O2 -Wall -Wextra -Iinclude src/framebuffer.cpp src/sprite.cpp \
    src/gpu.cpp tests/render_tests.cpp -o build/render_tests -ldl
```

**C# gameplay**

```bash
dotnet run --project gameplay-csharp/Tsbe.Gameplay.Tests -c Release
```

**Java gameplay**

```bash
cd gameplay-java
./build.sh
```

**Shaders** (only when you touch `render-cpp/shaders/*.vert` or `*.frag`)

```bash
render-cpp/tools/build_shaders.sh
```

That script compiles the GLSL with `glslangValidator` and rewrites
`render-cpp/shaders/embedded_shaders.hpp`. The compiled SPIR-V is committed, so a
normal build never needs a shader compiler.

## Native UI host and viewport HUD

`editor_settings.json` carries `ui_host = "webview" | "native"`. When it says
`native`, the Studio draws with the Rust/egui screen instead of React.

- **Desktop (Windows/Linux).** `tsbe_native_ui::launch::resolve()` reads the
  setting before a window exists, and the Tauri shell (`desktop/src/main.rs`)
  starts the native screen instead of a webview. From the settings panel,
  "Launch native UI" calls `save_host_settings` (validates with
  `EditorSettings::from_json` and atomically writes the launcher's settings
  file) and then `open_native_ui`, which respawns the binary with `--native-ui`
  and exits the webview process. A missing or malformed file falls back to the
  webview with a reason in the log.
- **Android.** `tsbe-native-ui` builds as a `cdylib` with the `jni` feature
  (`--no-default-features --features jni`). `src/jni_bridge.rs` exports
  `nativeCreate`, `nativeFrame` (RGBA bytes), `nativeTouch`, `nativeDestroy`,
  `nativeMemoryMb` and `nativeLastError` for
  `com.empireledger.game.TsbeNativeHost`. The Java side lives in
  `core-rust/crates/tsbe-native-ui/android/com/empireledger/game/TsbeNativeHostPlugin.java`:
  it loads `libtsbe_native_ui.so`, blits frames into a bitmap over the
  Capacitor webview at ≤ 30 fps and forwards touches. If the library is absent
  the plugin reports `available: false` and the webview stays in use. The NDK
  cross-compile needs `cargo-ndk`; the JNI handle rules are unit-tested on the
  host with `cargo test -p tsbe-native-ui --lib --features jni`.
- **Plain browser.** The choice is saved and the desktop/Android build picks it
  up on the next start.

The viewport HUD reads `FPS · Frame ms · Triangles · RAM MB`. RAM is memory the
app is using now, never `navigator.deviceMemory` (installed RAM): native
process RSS via `process_memory_mb` (Tauri, sysinfo) or the Android plugin,
otherwise `performance.memory.usedJSHeapSize` plus the wasm linear memory from
`studio_memory_json`, otherwise the wasm heap alone, otherwise a dash. It is
sampled every 2 s, not per frame. `ui-kit/studio/memory.ts` holds the pure
helpers and `tests/studio-memory.test.ts` covers the selection order.

Release signing material (`keys/tsbe-release.jks`, `keys/keystore.properties`)
is gitignored and never committed.

## License

Dual licensed under either of

- Apache License 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. It's the same arrangement Rust uses, so it's familiar to
contributors and compatible with projects that want to embed the engine.

## Contributing

PRs welcome. If you're fixing a bug, a test that fails before your change and
passes after it is worth more than a paragraph. If you're adding a feature, open
an issue first — we'd rather argue about the interface than review 2,000 lines
twice.

The engine targets a Mali-G57 class GPU (Vulkan 1.3, OpenGL 3.2) with a
100k triangles-per-model budget. Code that only works on a desktop GPU is a bug.

---

<sub>TSBE began life inside **Stories of Empires** and grew into its own engine.</sub>
