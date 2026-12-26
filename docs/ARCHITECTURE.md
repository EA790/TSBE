# The ShutBerry Engine (TSBE)

Architecture notes for a reusable, deterministic simulation and narrative engine.

**Core: Rust (200+ features), UI: React, Packaging: Tauri.**

The shipping engine is the Rust workspace in `core-rust/`: Rapier for physics,
Recast for navigation, wgpu for rendering, and AI on one background worker thread
so the interface never blocks on a simulation step. `engine-shell/` is the React
console that drives it — it sends commands and draws the answers, and runs no
simulation of its own. Tauri wraps the two into a native window for AppImage, EXE,
APK and AAB.

The catalog is 230 features, and the migration is measured, not announced:
`games/run-features.ts` and `apps/run-apps.ts` execute the Rust core for every
logic feature and fail if an id is duplicated or a number is missing from the
union. Today Rust owns physics, navigation, rendering, AI, all 65 game features
and all 50 app features. The game side is the thirteen gameplay logic modules (adaptive AI,
input, camera, scene graph, LOD, assets, animation, particles, lighting, sound,
save, time, networking), the four narrative modules (legacy, codex, mosaic,
procedural quests), sixteen world, UI and battle systems (multiverse, fog, hex,
iso, tilemap, sprite batch, HUD, mini-map, dialogue, quest log, inventory,
crafting, tech tree, units, formation, morale), thirteen simulation systems
(economy, terrain, social memory, culture, weather, day/night, diplomacy, trade,
espionage, religion, succession, rebellion, hero leveling), siege and battle
replay, and seventeen 3D modules (camera, renderer, skeletal animation, spatial
audio, particles, lighting, shadows, water, skybox, PBR, bloom, LOD, instancing,
frustum culling, occlusion culling, glTF and billboards). No TypeScript feature
copy is left in `games/`. Ported features keep their catalog id, group and public
API, which is what makes the runners comparable.

What remains in TypeScript is the web layer only: `web/` ships 30 request,
parse, persist and security features, and the 50 app features now live in Rust
alongside the games. The 50 components, 15 menus and 50 UX features are
React in `engine-shell/ui-kit/`, surfaced at `/ui.html`. Every feature carries a
deterministic self-check, so nothing is reported as done because the file exists.

---

## 1. What TSBE is

TSBE is the simulation core that Stories of Empires grew into needing, extracted
as a standalone engine. It owns *state and consequences*. It does not own pixels,
sound, input, files or platform APIs.

The host application — the existing TypeScript/Canvas game, a Kotlin Android app,
or a C++ tool — sends the engine **commands** and receives **events** and
**snapshots**. Everything that crosses the boundary is plain, versioned data.

Design rule: if a feature needs a canvas, a speaker, a clock or a file path, it
belongs to the host, not the core.

### Goals

- One simulation, identical results on every platform.
- Deterministic under a seed, so a save replays exactly and tests can assert it.
- Content-driven: campaigns, characters, endings and rules live in data, not code.
- A stable FFI surface that does not leak Rust types into host languages.
- Small enough to embed in a mobile app, strict enough to catch bad content early.

### Non-goals

- Rendering, UI layout, animation, audio synthesis.
- Networking, accounts, cloud saves, telemetry.
- An editor or asset pipeline beyond schema validation.
- Real-time action simulation; TSBE is turn/event driven with a fixed tick.

---

## 2. Language and binding strategy

The core is written once in Rust. It is deliberately `no_std`-friendly in the
simulation layer: no filesystem, no threads, no system clock. Each platform gets
a thin generated binding rather than a hand-written reimplementation.

| Target            | Bridge                        | Consumes                          |
| ----------------- | ----------------------------- | --------------------------------- |
| TypeScript / Web  | `wasm-bindgen`                | `wasm32-unknown-unknown` module   |
| Kotlin / Android  | `uniffi` (JNI)                | Kotlin bindings + native `.so`    |
| C++ / desktop     | `uniffi` C ABI + `cbindgen`    | C header over the same scaffolding |
| C / embedded      | `cbindgen`                    | flat C API                        |

`uniffi` generates the Rust FFI scaffolding and the Kotlin (and Swift/Python)
bindings from one interface definition. The scaffolding is itself a C ABI, so C++
and C consume the same symbols through `cbindgen`-generated headers. This keeps a
single source of truth for the boundary: the `.udl`/proc-macro interface.

`wasm-bindgen` covers the web target because it gives idiomatic ESM exports and
efficient `Uint8Array`/`BigInt` marshalling. The web build is a separate crate
that wraps the same core types; it must not fork behaviour.

**Rule:** no platform gets its own rules. If a behaviour cannot be expressed
through the shared command/event surface, it is a core feature or it is not a
feature.

---

## 2.1 What exists today

The games and apps packages are Rust now; `web/` is the only pure-TypeScript
feature package left, and it is the reference the rest of the shell is measured
against.

```
_engine/TSBE/
  games/          65 features: simulation, narrative, rendering, 3D
    core/         feature contract, seeded RNG, maths
    sim/ render/ ui/ battle/ world/ net/ narrative/ audio/
    three/        3D: camera, renderer, raycast, terrain, water, glTF, ...
    run-features.ts
  apps/           the runner for the 50 Rust app features
    core/         feature contract, byte helpers, host capabilities
    run-apps.ts
  web/             30 features: request, parse, persist, security
    run-web.ts
  ui/             the runner for the React surface
    run-ui.ts     one gate for components, menus and UX
    core/         color maths and the feature contract
  ../../engine-shell/ui-kit/
    components/   50 components, presentational only
    menus/        15 menu surfaces
    ux/           50 interaction features
    SurfaceView   the realm, rendered from a Rust surface
```

### The feature contract

A Rust feature is a value, not a claim. Each module implements one `AppFeature`
(or `Feature` for games):

```ts
export interface Feature {
  id: number;            // stable, matches the user's numbered list
  key: string;           // machine name
  name: string;          // human name
  group: string;         // folder/domain
  api: readonly string[]; // the public surface, so callers can discover it
  check(c: Checker): void | Promise<void>;
}
```

`check`/`run` is a unit test written as assertions (`eq`, `near`, `truth`,
`throws`), each with a sentence describing the behaviour. It runs headless:

```sh
cd _engine/TSBE/games && bun run run-features.ts        # 65 Rust features
cd _engine/TSBE/apps  && bun run run-apps.ts            # 50 Rust features
cd _engine/TSBE/ui    && bun run run-ui.ts              # 115 UI/UX features
cd _engine/TSBE/web   && bun run run-web.ts             # 30 TypeScript features
```

The runner sorts by id, refuses duplicate ids, and — on a full run — refuses
gaps in the sequence. A missing module therefore shows up as `MISSING feature
ids: 61` instead of a quietly smaller green total.

### Why checks instead of a bare test suite

The failure mode with a large feature list is a module that exists, compiles and
does nothing. A named assertion per behaviour makes "implemented" measurable, and
because the checks ship next to the code they cannot drift out of date. The
runner is the gate; a feature that is not checked is treated as not done.

### Conventions

- **Column-vector, row-major matrices.** `m[row * 4 + col]`, and `multiply(a, b)`
  applies `b` first. Stated once in `core-rust/crates/tsbe-features/src/math3d.rs` because getting it wrong is
  silent: an earlier `invert()` in the column-major convention inverted the
  transpose, which is invisible for rotations and wrong for translations.
- **Injected IO.** Nothing opens a file, socket or canvas. A loader takes bytes;
  a player takes samples; a sync engine takes a transport. The host supplies the
  edges, which is also what makes every feature testable in isolation.
- **Determinism.** Randomness comes from a seeded `Rng` with named streams, so
  two runs with the same seed produce identical output. Floating-point results
  in checks use `near`, never `eq`.
- **`types: []`.** The engine tsconfig deliberately has no ambient types, so a
  module cannot reach for a DOM or Node global by accident. The headless runner's
  two globals are declared narrowly in `globals.d.ts`.
- **Simulated vs native.** An app feature that needs a real platform service
  declares it: `AppFeature.requires` lists capabilities (`network`, `media`,
  `telephony`, ...) and `simulated: true` means the engine implements the
  protocol or logic while the host provides the device. See §2.2.

## 2.2 App features and the host boundary

50 features cannot all be real inside a browser sandbox. A VPN needs a TUN
device; SSH needs a socket; SMS needs telephony; a screen recorder needs a
capture API. The honest split is:

| Layer | Owner | Example |
| --- | --- | --- |
| protocol, format, scheduling, policy | engine (`apps/`) | SSH packet framing, ZIP central directory, DST-correct calendar |
| device, network, capture, permissions | host | socket connect, camera frames, notification banner |

So an app feature is the part that can be pure: a codec, a parser, a protocol
state machine, a scheduler, a cipher. The host injects the edge through a
capability object, and the feature's check exercises the logic with a fake host.
`simulated: true` on a feature means exactly this: the engine half is real and
tested, the device half belongs to the app shell.

## 2.3 UI and UX packages

Phases 3 and 4 add two packages beside the game, holding three feature groups.
They are still pure TypeScript — no DOM, no canvas, no platform import — so the
same runner proves them headlessly.

```
_engine/TSBE/
  ui/
    components/    50 features: the component library
    menus/         15 features: menu types and their models
    core/          tokens, text measurement, layout, patterns, draw model
    run-ui.ts      the single gate for all three groups
  ux/              50 features: interaction behaviour
```

### The UI contract: data, not draw calls

A component returns a display list plus hit regions; it never draws. That
inversion is what makes a visual component testable in Bun: the layout, the
bounds, the hit target and the copy can all be asserted without a browser, and
the host's canvas renderer consumes the same data it would have received from a
hand-written scene.

- **Text is measured without a DOM.** `ui/core/text.ts` models per-character
  advance by character class, so wrapped and truncated text is checked against
  the same measure the host will use. No font is required to know whether a
  label overflows.
- **Hit testing is topmost-first.** Components emit ordered `HitRegion`s, so an
  overlay's scrim wins over the card beneath it, as it must on screen.
- **`contract` states the host's obligation.** `paint` means the display list is
  the whole story; `paint+input` means pointer or key events must also be
  forwarded; `host-api` means a real platform service is required and only the
  model half lives here. Four of the 115 features are `host-api`: File Pickers,
  Haptics, Screen reader support and Voice commands. They are labelled rather
  than faked.
- **Tokens are the type system.** Playfair Display for display copy, Inter for
  text, IBM Plex Mono for figures; the palette (`#0A1128` / `#D4AF37` /
  `#4A6FA5`) and its light counterpart live in `ui/core/tokens.ts`, with
  contrast checked at the surface level rather than assumed.

Menus share one model in `ui/menus/_menu.ts` and one placement routine
(`placePanel`: try the preferred side, flip, then clamp to the margin), so a
popover and a mega menu cannot disagree about whether they fit. Keyboard
stepping and typeahead are also shared, which is why every menu responds to the
arrow keys identically.

### The UX contract: behaviour with boundaries

The 50 UX features are the interaction rules the surface obeys, written as pure
functions with named boundaries — the millisecond a hold becomes a context menu,
the travel that commits a swipe, the point at which a load must admit it is
slow — and each boundary is an assertion. The components render that state and
send a command; they do not decide what a command means.

Two-finger input is summarised rather than guessed: `pinchRotate` takes the
previous and current pair of touches and returns a scale and a rotation, and
`recognise` classifies a single pointer from its start, end and timestamps.
Both are pure, so a check passes numbers instead of synthesising DOM events, and
a phone is still needed to judge whether the result feels right.

Motion, haptics and gestures all sit behind the same reduced-motion rule:
`motionDuration` returns zero when the person has asked for less movement, while
the end state still applies. Haptics go through `fireHaptic`, which reports
whether a platform actually delivered the pulse rather than pretending it did.



### All 115 features

Components (`ui/components/`), 50:

| # | Feature | # | Feature |
| ---: | --- | ---: | --- |
| 1 | Buttons | 26 | Galleries |
| 2 | Sliders | 27 | Calendars |
| 3 | Toggles | 28 | Color Pickers |
| 4 | Inputs | 29 | File Pickers |
| 5 | Cards | 30 | Date / Time Pickers |
| 6 | Lists | 31 | Rating Stars |
| 7 | Grids | 32 | Tags |
| 8 | Tabs | 33 | Segmented Controls |
| 9 | Modals | 34 | Switches |
| 10 | Toasts | 35 | Radio Groups |
| 11 | Badges | 36 | Checkboxes |
| 12 | Chips | 37 | Dropdowns |
| 13 | Progress Bars | 38 | Search Bars |
| 14 | Spinners | 39 | Navigation Bars |
| 15 | Avatars | 40 | Sidebars |
| 16 | Tooltips | 41 | Footers |
| 17 | Breadcrumbs | 42 | Headers |
| 18 | Pagination | 43 | Hero Sections |
| 19 | Accordions | 44 | Banners |
| 20 | Steppers | 45 | Alerts |
| 21 | Timelines | 46 | Empty States |
| 22 | Charts | 47 | Skeletons |
| 23 | Tables | 48 | Dividers |
| 24 | Trees | 49 | Spacers |
| 25 | Carousels | 50 | Stat Tiles |

Menus (`ui/menus/`), 15:

| # | Menu |
| ---: | --- |
| 1 | Dropdown Menu |
| 2 | Floating Menu |
| 3 | Context Menu |
| 4 | Popover |
| 5 | Bottom Sheet |
| 6 | Side Sheet |
| 7 | Mega Menu |
| 8 | Full-screen Menu |
| 9 | Radial Menu |
| 10 | Accordion Menu |
| 11 | Tree Menu |
| 12 | Tabbed Menu |
| 13 | Ribbon |
| 14 | Pie Menu |
| 15 | Hamburger |

UX behaviour (`engine-shell/ui-kit/ux/`), 50:

| # | Feature | # | Feature |
| ---: | --- | ---: | --- |
| 1 | Micro-interactions | 26 | Error states |
| 2 | Haptics | 27 | Empty states |
| 3 | Fade animations | 28 | Success states |
| 4 | Slide & zoom animations | 29 | Confirmation dialogs |
| 5 | Scroll rubber-banding | 30 | Undo / Redo |
| 6 | Pull-to-refresh | 31 | Auto-save |
| 7 | Swipe-to-action | 32 | Drag-and-drop |
| 8 | Long-press | 33 | Multi-select |
| 9 | Hover states | 34 | Range selection |
| 10 | Focus states | 35 | Infinite scroll |
| 11 | Keyboard navigation | 36 | Focus trapping |
| 12 | Screen reader support | 37 | Keyboard shortcuts |
| 13 | Colour blind mode | 38 | Parallax scrolling |
| 14 | Dynamic font sizing | 39 | Snap scroll |
| 15 | High contrast mode | 40 | Smooth transitions |
| 16 | Reduced motion | 41 | Sticky headers |
| 17 | Gesture navigation | 42 | Context menus |
| 18 | Voice commands | 43 | Toast notifications |
| 19 | Dark / light mode | 44 | Snackbars |
| 20 | Theme switching | 45 | Progress indicators |
| 21 | Localization (RTL) | 46 | Skeleton screens |
| 22 | Tooltips | 47 | Pull-down menus |
| 23 | Onboarding | 48 | Zoomable images |
| 24 | Tutorials | 49 | Image sliders |
| 25 | Loading states | 50 | Multi-touch gestures |

Run all three groups from `ui/`:

```sh
cd _engine/TSBE/ui
bun run run-ui.ts              # 115 features (50 components, 15 menus, 50 ux)
bun run run-ui.ts ux           # one group
bun run run-ui.ts --list       # ids, keys and host contracts
```

The runner refuses duplicate ids and, on a full run, gaps in each range, so a
missing component cannot hide behind a menu that happens to share its number.

## 2.4 Web UI and core packages

Phase 5 adds the web package: ten features for the page itself and twenty for
talking to a network. It stays inside the same constraints as the rest of the
engine — vanilla TypeScript, `types: []`, no React and no DOM — which decides
what each feature can honestly be.

```
_engine/TSBE/
  web/
    ui/           1–10: layouts, responsive, PWA, theming, motion, forms,
                  SEO, analytics, accessibility, error tracking
    core/        11–30: network, parsers, persistence, security, data,
                  resilience, URLs, configuration, logging
    run-web.ts    the single gate for both areas
```

```sh
cd _engine/TSBE/web
bun run run-web.ts             # 30 features (10 ui, 20 core)
bun run run-web.ts core        # one area
bun run run-web.ts --list      # ids, keys, boundaries
```

### Why `boundary` exists

The browser supplies `fetch`, `WebSocket`, `localStorage`, a service-worker
container and the DOM. None of those exist in this package, so a web feature is
always the part that can be a pure function of its inputs: a request builder, a
cache decision, a parser, a state machine. Each feature declares what the host
still has to do.

| Boundary   | Meaning                                                                 | Count |
| ---------- | ----------------------------------------------------------------------- | ----- |
| `pure`     | The exported function is the whole behaviour.                            | 26    |
| `host-api` | The model is real and checked; a platform API must drive it.             | 4     |

The four host-api features are PWA (service worker and Cache Storage), HTTP
(fetch), WebSockets (the socket) and storage (localStorage / IndexedDB).

### All 30 features

| Id | Feature | Area | Boundary |
| -- | ------- | ---- | -------- |
| 1 | Web layouts: grid, flex, custom properties | ui | pure |
| 2 | Responsive design: breakpoints | ui | pure |
| 3 | PWA: manifest, cache policy, offline | ui | host-api |
| 4 | Theming: light/dark, custom fonts | ui | pure |
| 5 | Animations: keyframes, transitions, reduced motion | ui | pure |
| 6 | Forms: validation, file checks, multipart | ui | pure |
| 7 | SEO: meta, Open Graph, JSON-LD, sitemap | ui | pure |
| 8 | Analytics: local page views and events | ui | pure |
| 9 | Accessibility: ARIA, focus order, skip link | ui | pure |
| 10 | Error tracking: fingerprints, boundary decisions | ui | pure |
| 11 | HTTP client: requests, retry policy | core | host-api |
| 12 | WebSockets: reconnect and queueing | core | host-api |
| 13 | REST client: path and query building | core | pure |
| 14 | GraphQL: validation and envelope | core | pure |
| 15 | JSON parser: budgets, prototype guard | core | pure |
| 16 | XML parser: strict scanner, CDATA, entities | core | pure |
| 17 | HTML parser: tree and selector subset | core | pure |
| 18 | Storage: namespaced keys, TTL, quota, index | core | host-api |
| 19 | Session manager: expiry, roles, summaries | core | pure |
| 20 | Cookie manager: scoping and prefix rules | core | pure |
| 21 | Security: CORS and CSP headers | core | pure |
| 22 | Caching: freshness, revalidation, snapshot | core | pure |
| 23 | Compression: gzip framing and negotiation | core | pure |
| 24 | Serialization: JSON and urlencoded bodies | core | pure |
| 25 | Rate limiting: token bucket, sliding window | core | pure |
| 26 | Retry logic: exponential backoff with jitter | core | pure |
| 27 | Timeout manager: deadlines and cancellation | core | pure |
| 28 | URL parser: RFC 3986 subset and queries | core | pure |
| 29 | Environment manager: schema, secrets, guards | core | pure |
| 30 | Logging: structured lines and redaction | core | pure |

### Decisions worth keeping

- **The checks are the implementation claim.** Every feature's self-check drives
  the real export, including the error paths. A feature that throws from its
  check fails the runner; nothing is reported as done because the file exists.
- **Injected clock, timer and jitter.** Retry and timeout take `now`, `sleep` and
  `schedule` as arguments, so a check asserts "waited 375 then 750 ms" without
  sleeping, and the host supplies the real timer.
- **One helper, one behaviour.** Escaping, UTF-8, hashing, header handling,
  query encoding and the sensitive-key list live in `core/_shared.ts`. Three
  copies of a redaction regex means one of them will miss `authorization`.
- **A CSP that cannot be half-applied.** `buildCsp` refuses `'none'` beside
  another source and a nonce beside `'unsafe-inline'`, because browsers ignore
  the inline permission when a nonce is present.
- **Compression is honest about ratio.** `gzipEncode` emits real stored DEFLATE
  blocks: the header, CRC-32 and size are correct and verified on decode, but
  the payload is not compressed. Brotli is negotiated and encoded by the host.
  The feature's note says this rather than implying a compressor exists.
- **Analytics cannot leave the device.** There is no transport in the feature;
  `flushAnalytics` returns the batch to the caller, and query strings are
  stripped before buffering.
- **Configuration never logs a value.** `readEnv` reports every problem in one
  pass and its errors name keys only; `publicConfig` drops secrets before the
  browser sees anything.
- **URLs are one parser.** `http.ts` and the service-worker router use
  `core/url.ts`; a `split('?')` in a second place is how a pathname keeps its
  query string.

---

## 3. Crate layout

A Cargo workspace, built and tested with `cargo test` from `core-rust/`.

```
_engine/TSBE/
  README.md              ← this document
  core-rust/
    Cargo.toml           ← workspace manifest (edition 2024, pinned toolchain)
    crates/
      tsbe-core/         ← deterministic state, maths, feature contract, AI
      tsbe-physics/      ← Rapier world: bodies, stepping, raycasts
      tsbe-nav/          ← Recast navmesh, polygon-graph A*, grid A*
      tsbe-gpu/          ← wgpu pipeline, indexed draw, offscreen readback
      tsbe-engine/       ← feature registry across all four subsystems
      tsbe-native/       ← background worker thread + C ABI (desktop host)
      tsbe-wasm/         ← wasm-bindgen bridge (web)
    scripts/             ← build-wasm.sh
  engine-shell/          ← React console: bridge, panels, wasm module
  desktop/               ← Tauri shell; its commands call tsbe-native
```

The desktop shell carries a headless self-check, because a build box often has no
display: `desktop/target/release/stories-of-empires --self-test` runs the same
command bodies the webview invokes (self-check suite, navmesh query, grid path,
AI choice, single-consumption of a job id) and exits non-zero if any fails.
`TSBE_TRACE=1` logs each command and its result size, which distinguishes a
webview that failed to load from one that is merely idle.

The subsystem crates above are what compiles today. The content, simulation and
uniffi sections further down are the design for the turn/event layer those
crates will host; they are labelled planned rather than implied to exist.

### `tsbe-core`

The bottom of the stack. Owns the feature contract, the render scene description
(culling, matrix math) and the AI scoring used by `tsbe-engine`. `tsbe-physics`
wraps Rapier, `tsbe-nav` wraps Recast and owns the path query because Recast 1.0
ships generation only, and `tsbe-gpu` owns the wgpu device and pipeline.

Recast's tuning is derived from the agent rather than hand-set:
`cell_size = agent_radius / 3`, with the field padded so border erosion never
eats the playable floor. The original zero-polygon build was a unit mismatch —
a one-metre game cell was being treated as one voxel — so a three-cell corridor
eroded to nothing. `NavConfig` now keeps world units and voxel resolution
separate, and a regression test asserts a narrow corridor still yields polygons.

The old deterministic-state notes below still describe the simulation layer:

- `HistDate`-style calendar maths (no year zero, seasons, spans).
- Seeded RNG with a named stream per system, so adding a system cannot shift
  another system's rolls.
- Stable ids (newtypes over integers or fixed-width strings).
- Ordered maps/sets and a deterministic iteration policy.
- Fixed-point or integer arithmetic for values that must round identically.

No `f32`/`f64` in authoritative state where a platform could differ. Floating
point is allowed for presentation values computed *outside* the save.

### Content layer — planned as `tsbe-content`

Content is data, and data is compiled before the simulation sees it.

- Schemas in `serde` + a validation pass that produces readable, located errors.
- A content bundle id and hash, recorded in every save.
- Cross-reference checks: every ending points at a real event, every referenced
  character exists, every date is in range, every requirement is satisfiable.
- No content is written from memory by the engine; it is supplied and validated.

The host may ship JSON, but the engine only accepts a compiled bundle. That keeps
startup errors out of the middle of a campaign.

### Simulation layer — planned as `tsbe-sim`

The systems layer, split by domain rather than by scene:

| Module       | Responsibility                                             |
| ------------ | ---------------------------------------------------------- |
| `calendar`   | advancing time, seasons, ages, reign lengths               |
| `people`     | characters, stats, traits, talents, relationships          |
| `society`    | population, happiness, unrest, culture                     |
| `economy`    | treasury, income, upkeep, trade                            |
| `diplomacy`  | factions, treaties, claims, opinion                        |
| `war`        | armies, battles, attrition, occupation                     |
| `narrative`  | campaign graph, choices, requirements, endings             |
| `world`      | regions, ownership, adjacency, snapshots                   |

Systems read a shared immutable snapshot of the tick's start state and write
deltas through a command buffer. That makes ordering explicit and keeps one
system from silently reading another's half-applied changes.

### FFI layer — `tsbe-native` today, uniffi planned

`tsbe-native` is the only crate allowed to expose `extern` symbols. It:

- Defines opaque engine handles.
- Encodes commands, events and snapshots as versioned bytes (CBOR to start).
- Owns the error type that crosses the boundary: code, message, optional context.
- Never exposes Rust generics, lifetimes, traits or references to the host.

### Bindings — `tsbe-wasm` today, uniffi and C++ planned

Thin adapters. They translate host-native values to the FFI byte contract and
back. No simulation logic, no content decisions, no defaults that differ per
platform. Each ships a smoke test that loads a fixture save, ticks it and compares
a checksum.

---

## 4. Host contract

The engine is a state machine with a small, stable surface. Names are indicative;
the exact spelling is fixed when the FFI interface is written.

| Call          | Direction        | Purpose                                            |
| ------------- | ---------------- | -------------------------------------------------- |
| `create`      | host → engine    | seed, content bundle, options; returns a handle     |
| `load`        | host → engine    | restore a versioned save; returns a handle          |
| `command`     | host → engine    | one intent: choose, advance, queue, cancel          |
| `tick`        | host → engine    | advance by a bounded duration or to the next pause  |
| `drainEvents` | engine → host    | ordered events since the last drain                 |
| `snapshot`    | engine → host    | read model for rendering and menus                  |
| `save`        | engine → host    | versioned, checksummed bytes                        |
| `destroy`     | host → engine    | release the handle                                  |

Properties the host can rely on:

- A command is validated before it mutates anything. Rejected commands return a
  structured reason and change no state.
- Events are ordered and replayable. The same seed, content and command sequence
  produces byte-identical saves.
- `tick` can be called with arbitrary durations; the engine internally steps a
  fixed tick and reports how many it ran.
- Nothing reads the wall clock, the environment or the network.

The host owns: frame timing, input mapping, rendering, audio, localisation,
storage location, and the decision of when to pause.

---

## 5. Determinism

Determinism is a feature, not an implementation detail. It is what makes saves
portable, tests meaningful and bug reports reproducible.

- **Seeded streams.** One root seed; each system derives a named stream. Adding a
  new roll in `war` must not perturb `society`.
- **Fixed tick.** Simulation advances in whole ticks. Presentation interpolation
  happens in the host.
- **Ordered containers.** No iteration over a hash map in a code path that
  affects state. Stable ids, sorted iteration, explicit tie-breaks.
- **No ambient input.** No clock, no locale-dependent formatting, no environment
  variables, no random device after seeding.
- **Integer state.** Authoritative values are integers or fixed-point. Floating
  point is for display only.
- **Golden saves.** A small set of recorded command sequences and their expected
  save checksums run in CI on every change.

---

## 6. Save format

- Versioned envelope: engine version, content bundle hash, seed, tick, checksum.
- Payload encodes the full authoritative state, not a diff.
- Unknown newer versions are refused with a clear error; older versions migrate
  through explicit, tested steps.
- The host stores the bytes; the engine never chooses a path.
- Snapshots are derived and never saved.

A save from any binding must load in any other binding of the same engine and
content version. That is tested, not assumed.

---

## 7. Content pipeline

1. Authors write JSON (or a future editor exports it).
2. `tsbe-content` validates structure, references, dates and reachability.
3. The bundle is compiled to a canonical form and hashed.
4. The hash travels in the save, so a save cannot silently load different content.
5. Invalid content fails at build/startup with file, path and reason — never
   halfway through a campaign.

Engine code contains no historical facts and no campaign text. Those are content.
This mirrors the existing project rule: facts are fetched and cited, never typed
from memory.

---

## 8. Threading and platform notes

- The core is single-threaded and re-entrant only through separate handles.
- The host may run a handle on a worker thread; it must not call one handle from
  two threads at once.
- Web: the wasm module runs on the main thread initially; a worker build is a
  later, separate packaging concern, not a core change.
- Android: the native library is loaded once; each game session owns one handle.
- Memory: no global mutable state, so two sessions can coexist in one process.

---

## 8.1 Packaging and artefacts

`build/run-build.ts` is the one packaging entry point. Tauri produces the
desktop binaries; Capacitor and Gradle produce the Android ones.

```sh
cd _engine/TSBE/build
bun run run-build.ts plan                  # toolchain, targets, signing status
bun run run-build.ts web                   # tsc + vite → dist/
bun run run-build.ts android --target all  # APK + AAB
bun run run-build.ts desktop --target all  # AppImage + Windows EXE
bun run run-build.ts all                   # web → android → desktop → verify
bun run run-build.ts verify                # re-check what is already built
```

Artefacts never land in the source tree. They are copied to `$TSBE_DIST`
(default `~/.cache/freecode-deps/tsbe-dist`) together with a `manifest.json`
holding each name, size, SHA-256 digest and the checks it passed:

| Artefact | Produced by                          | Verified by                                      |
| -------- | ------------------------------------ | ------------------------------------------------ |
| APK      | Capacitor sync + `assembleRelease`   | `apksigner verify --print-certs` (v1+v2+v3)       |
| AAB      | Capacitor sync + `bundleRelease`     | zip layout: `BundleConfig.pb`, `base/manifest/…`  |
| AppImage | `tauri build --bundles appimage`     | ELF magic, AppImage type-2 header, `file`          |
| EXE      | `tauri build --target x86_64-pc-windows-gnu` | MZ header, PE32+ x86-64 via `file`        |

**Signing is a file, never a flag.** Gradle reads `android/keystore.properties`,
which points at `_engine/TSBE/keys/tsbe-release.jks`; the orchestrator only
reads the `storeFile` line to assert it still resolves to that keystore. It
refuses `--sign` and `--unsigned`, and it never reads or prints a password.

Toolchain the gate expects: a JDK 21+ (Capacitor 7 compiles with `--release 21`),
Android SDK platform 35 with build-tools 35.0.0, WebKitGTK 4.1 development
headers, `mingw-w64`, and `@tauri-apps/cli`. `plan` reports each as present or
missing, so a failed build is diagnosed before it starts.

---

## 9. Testing strategy

| Layer        | What is checked                                                  |
| ------------ | ---------------------------------------------------------------- |
| core         | calendar maths, RNG stream isolation, ordered containers         |
| content      | schema errors, broken references, unreachable content, hashes    |
| sim          | each system in isolation, then combined ticks                    |
| determinism  | golden command sequences → identical save checksums              |
| ffi          | encode/decode round-trips, version rejection, error mapping      |
| bindings     | one smoke test per target: load fixture, tick, compare checksum  |
| features     | 260 self-checks across games, apps, ui, ux and web               |

Property tests cover invariants (stats stay in range, treasury cannot go NaN,
dates never produce a year zero). The binding smoke tests are the guard against
platform drift.

---

## 10. Milestones

Each milestone ends with a report before the next begins.

0. **Feature packages** — `games/` (65 features) and `apps/` (50 features)
   in Rust; the React surface (50 components + 15 menus + 50 interaction
   features in `engine-shell/ui-kit/`); and the Phase 5 `web/` package (10 web
   UI + 20 core) still in TypeScript, with the self-check runners as the gate.
   Done; 260 features, 0 failing, and the TypeScript web package remains the
   behavioural reference for the rest. The React surface settles the visual and
   interaction contract; the web package settles the request, parse, persist and
   security contracts, with four features marked as needing a host API.

1. **Core skeleton** — workspace, ids, calendar, seeded RNG, ordered collections,
   golden-save harness. No gameplay.
2. **Content and validation** — schemas, compiler, bundle hash, readable errors.
3. **Simulation v1** — calendar, people, narrative graph, choices, endings.
4. **FFI v1** — command/event/snapshot contract and error mapping.
5. **TypeScript binding** — wasm build plus a headless replay test.
6. **Kotlin binding** — uniffi artefacts, JNI load, Android smoke test.
7. **C++ binding** — C ABI headers and a desktop smoke test.
8. **World systems** — society, economy, diplomacy, war, world regions.

---

## 11. Relationship to this repository

This folder is tracked in the game repository alongside the game and mirrored to
`github.com/EA790/TSBE`. Signing material (`keys/`), generated wasm (`core-rust/pkg/`)
and Cargo target directories stay gitignored. Stories of Empires continues to run on its
hand-written TypeScript/Canvas stack; TSBE is developed beside it and will only be
adopted once the binding and determinism tests justify it.

The feature packages are the exception to "design only": they are real,
executable code. They exist so the API shapes and edge cases are settled by
running them, not by describing them, before any of it is ported to Rust.

The existing game remains the reference for behaviour and content shape. When a
rule moves into TSBE, the TypeScript implementation is retired in the same change,
not left to drift.

## Studio native host and viewport HUD

`editor_settings.json`'s `ui_host` (`webview` | `native`) is resolved at start by
`tsbe-native-ui/src/launch.rs`. On desktop, `tsbe-native-ui` owns the egui
painter and `window.rs` the X11 window; the Tauri shell (`desktop/src/main.rs`)
branches to it before creating a webview and exposes:

- `open_native_ui` — respawn `current_exe --native-ui` and exit the webview process,
- `save_host_settings(text)` — validate with `EditorSettings::from_json` and
  atomically replace the launcher's settings file (`write_settings`),
- `process_memory_mb()` — current process RSS as JSON (`memory.rs`, sysinfo).

On Android the same `NativeHost` is exposed through JNI
(`tsbe-native-ui/src/jni_bridge.rs`, feature `jni`, `cdylib` lib): the Java
`TsbeNativeHostPlugin` calls `nativeCreate`/`nativeFrame`/`nativeTouch` and
blits RGBA bytes into a bitmap over the webview. Pointer and key rules live in
`tsbe-native-ui/src/input.rs` so X11 and Android hit-test identically.

The React hand-off lives in `engine-shell/ui-kit/studio/host-launch.ts`
(`detectEnvironment`, `launchNativeHost`, `parseNativeMemory`,
`nativeRamReader`). RAM and HUD formatting live in
`engine-shell/ui-kit/studio/memory.ts`: native RSS → JS heap + wasm heap → wasm
heap → dash. `tsbe-wasm` exports `studio_memory_json` for the wasm heap size.
The viewport HUD in `EditorShell.tsx` renders `FPS · Frame ms · Triangles · RAM
MB`; RAM is sampled on a 2 s interval.
