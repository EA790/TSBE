# Java fallback and Android host

This package is the Android-side safety net. It has no dependencies, no Gradle
and no Maven: `build.sh` compiles it with a bare JDK, and the self-test runs on
an ordinary desktop JVM. That is deliberate — the fallback has to be buildable on
a stripped CI image, because the machines that need a fallback are not the
machines with a full toolchain.

Two jobs, kept apart:

- **`AndroidHost`** decides, once, whether the app runs on the Rust core or on
  the Java fallback, and never throws while doing it. It is free of `android.*`
  types so this decision can be tested without an emulator.
- **`FallbackRuntime`** is the editor surface for the fallback path: a scene, a
  log, a save file, and the input/asset expectations the Android activity needs.

## Layout

| File | Role |
| --- | --- |
| `src/main/java/sh/tsbe/fallback/NativeBridge.java` | JNI declarations; loading is allowed to fail and records why |
| `src/main/java/sh/tsbe/fallback/AndroidHost.java` | Chooses Native / Fallback / Broken, with a logged reason |
| `src/main/java/sh/tsbe/fallback/DeviceProfile.java` | Grades a device from a probe (tier + reason), never invents a tier |
| `src/main/java/sh/tsbe/fallback/FallbackScene.java` | The scene the editor shows when the Rust core is absent |
| `src/main/java/sh/tsbe/fallback/FallbackRuntime.java` | Lifecycle, input dispatch, frame stepping for the fallback |
| `src/main/java/sh/tsbe/fallback/FallbackStore.java` | Atomic save/load, corrupt-file quarantine |
| `src/main/java/sh/tsbe/fallback/Log.java` | Ring buffer + sink interface, so the host can show its own log |
| `src/main/java/sh/tsbe/fallback/SelfTest.java` | 89 checks, run by `build.sh` |
| `jni/tsbe_jni.c` | Thin JNI shim; forwards to the real `tsbe_*` symbols |
| `build.sh` | Compiles, generates JNI headers, builds the shim, runs the self-test |

## Build and test

```sh
cd _engine/TSBE/gameplay-java
./build.sh                     # uses javac on PATH
JAVA_HOME=/path/to/jdk ./build.sh   # or point it at a JDK
```

Requirements: JDK 17 or newer (the code uses records and `var`) and a C compiler
for the shim. Output:

- `build/classes` — the compiled classes
- `build/native/libtsbe_jni.so` — the shim

The self-test prints one line per group and ends with `PASS 89 checks, 0 failures`
(or a failure list and a non-zero exit). It runs with the native library absent
on purpose: that is the fallback path, and it must be the tested default.

Run the app with the libraries on the search path:

```sh
java -Djava.library.path=build/native -cp build/classes sh.tsbe.fallback.SelfTest
```

`libtsbe_native.so` (the Rust core, built by the `tsbe-native` crate) must sit in
the same directory as `libtsbe_jni.so` for the JNI calls to resolve. Without it,
`NativeBridge.loaded()` is false and the host opens the fallback.

## The JNI contract

`jni/tsbe_jni.c` is the only C in this package. Each Java method maps to a symbol
the Rust core already exports; nothing about the simulation is reimplemented
here.

| Java | JNI shim | Rust export |
| --- | --- | --- |
| `workerStart()` | `Java_sh_tsbe_fallback_NativeBridge_workerStart` | `tsbe_worker_start` |
| `submitNavMeshPath(rows, ...)` | `..._submitNavMeshPath` | `tsbe_submit_navmesh_path` |
| `takeJson(job)` | `..._takeJson` | `tsbe_take_json` |
| `waitJson(job)` | `..._waitJson` | `tsbe_wait_json` |
| `runNow(kind)` | `..._runNow` | `tsbe_run_now` |

Rules that the shim follows:

- A null or malformed Java string becomes a null C string, and the Rust side
  reports the error; the shim never dereferences null.
- `submitNavMeshPath` returns a job id, and `takeJson` returns null while the
  worker is busy. The Java caller polls; it does not block the UI thread.
- Every local reference is released, and no exception is thrown across the JNI
  boundary. If a symbol is missing, the shim returns a failure value and Java
  treats it as "native unavailable" rather than crashing the process.

## Device grading

`DeviceProfile.choose(probe, log)` maps a probe (API level, RAM, GPU string,
Vulkan support) onto a tier. It answers with a reason and never upgrades a device
it cannot identify: an unknown GPU gets the safe tier. The host logs the choice
once at startup, so a bug report carries the decision.

## How it plugs into the Android app

The Capacitor Studio app in `android/` does not call this package yet; it is a
library plus a self-test, not an Activity. The integration is:

1. Build the Rust core for the device ABI and copy `libtsbe_native.so` into
   `android/app/src/main/jniLibs/<abi>/`.
2. Copy `libtsbe_jni.so` beside it.
3. Add `build/classes` (or a jar of it) to the app's classpath.
4. From the Activity's `onCreate`, call
   `new AndroidHost(new Log(...)).open(probe, levelRows)` and branch on the
   returned `Session.mode()`.

Steps 1–3 are packaging; step 4 is deliberately small so the Activity stays a
lifecycle shell. `_agent_docs/ANDROID_BUILD.md` covers the SDK and the APK.

## What is verified here

- `./build.sh` compiles every class, generates the JNI headers, builds
  `libtsbe_jni.so` and passes 89 checks on JDK 21.
- The fallback path is the one exercised: no native library is loaded during the
  self-test.
- The native path (`AndroidHost` → `workerStart` → Rust) compiles but is not
  executed here, because it needs a device or a desktop build of
  `libtsbe_native.so`. The C# bridge on desktop exercises the same Rust symbols,
  which is the cross-check that the ABI names are right.
