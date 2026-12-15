
## App port status (Rust)

- `core-rust/crates/tsbe-apps` holds all 50 app ports; ids 1..50 are complete,
  green and contiguous. `cargo test --offline -p tsbe-apps` is 51 passing
  (50 modules + the registry contract test).
- There are no `todo!` stubs left and no TypeScript feature files: `apps/` keeps
  only `run-apps.ts`, `core/{feature,host,bytes,random}.ts` and `globals.d.ts`.
- `apps/run-apps.ts` is now a Rust runner: it shells out to
  `cargo run --offline -p tsbe-apps --bin tsbe-app-run`, keeps the duplicate-id
  and 1..50 contiguity gates, and prints `50 app features in Rust, 0 failing`.
- All 50 features are ported to Rust, so a new app feature must be added in
  `tsbe-apps` (metadata + `run`), not as a TypeScript module. Ports keep the
  original id, key, group and public API so the runners stay comparable.
- One subagent runs at a time in this workspace; extra batches fail with "all runs
  are busy". Port serially or hand work to a single child.
- Features whose arithmetic relies on JS semantics need the Rust equivalent:
  `Map`/`Set` → `BTreeMap`/`HashSet`, `Infinity` → `f64::INFINITY`/`NEG_INFINITY`,
  `Math.imul` → `wrapping_mul` on `u32`, and JS `%` on negatives stays C `%`.
- `qr` must keep exact GF(256)/Reed–Solomon/mask parity; `server` byte serialises
  responses; `tts`/`stt` depend on `f64` maths and sorted iteration order.
