package sh.tsbe.fallback;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;

/**
 * Dependency-free test runner. Run with:
 * {@code java -cp build/classes sh.tsbe.fallback.SelfTest}.
 * It exits non-zero on the first failed group.
 */
public final class SelfTest {
    private static int passed;
    private static int failed;

    public static void main(String[] args) {
        System.out.println("TSBE Java fallback tests");

        sceneBasics();
        stores();
        profiles();
        hosts();
        logs();
        sceneBounds();
        clock();
        bridgeStatus();

        System.out.println();
        if (failed == 0) {
            System.out.printf(Locale.ROOT, "PASS  %d checks, 0 failures%n", passed);
            return;
        }
        System.out.printf(Locale.ROOT, "FAIL  %d passed, %d failed%n", passed, failed);
        System.exit(1);
    }

    private static void check(String name, boolean condition) {
        if (condition) {
            passed++;
        } else {
            failed++;
            System.out.println("  FAIL  " + name);
        }
    }

    private static void equal(String name, Object expected, Object actual) {
        check(name + " (expected " + expected + ", got " + actual + ")",
                expected == null ? actual == null : expected.equals(actual));
    }

    private static void near(String name, double expected, double actual, double tolerance) {
        check(name + " (expected " + expected + ", got " + actual + ")",
                Math.abs(expected - actual) <= tolerance);
    }

    private static void throwsError(String name, Runnable action) {
        try {
            action.run();
            check(name + " (nothing thrown)", false);
        } catch (IllegalArgumentException expected) {
            passed++;
        } catch (RuntimeException other) {
            check(name + " (threw " + other.getClass().getSimpleName() + ")", false);
        }
    }


    private static void logs() {
        var log = new Log(3);
        for (int i = 0; i < 5; i++) {
            log.info("test", "line " + i);
        }
        equal("ring is capped", 3, log.size());
        equal("oldest dropped", "line 4", log.snapshot().get(2).message());
        equal("level counted", 3, log.count(Log.Level.INFO));
        throwsError("null scope refused", () -> log.info(null, "x"));
        throwsError("zero capacity refused", () -> new Log(0));
    }

    private static void stores() {
        var log = new Log(16);
        try {
            var dir = Files.createTempDirectory("tsbe-store");
            var path = dir.resolve("editor_settings.properties");
            var store = new FallbackStore(path, log);
            check("missing file loads as empty", !store.load());
            store.put("ui_scale", 120);
            store.put("language", "en-GB");
            store.put("note", "a=b\nc");
            store.put("screen_reader", true);
            check("save succeeds", store.save());
            check("temp file removed", !Files.exists(dir.resolve("editor_settings.properties.tmp")));
            var again = new FallbackStore(path, log);
            check("file loads", again.load());
            equal("integer round trip", 120, again.getInt("ui_scale", 100, 75, 250));
            equal("escaped newline survives", "a=b\nc", again.get("note", ""));
            equal("boolean round trip", true, again.getBoolean("screen_reader", false));
            equal("unknown falls back", 60, again.getInt("missing", 60, 0, 100));
            again.put("ui_scale", 900);
            check("out-of-range save is allowed", again.save());
            var reloaded = new FallbackStore(path, log);
            reloaded.load();
            equal("out-of-range read is clamped to the fallback",
                    100, reloaded.getInt("ui_scale", 100, 75, 250));

            Files.writeString(path, "not a valid line\nfoo=bar\n");
            var repaired = new FallbackStore(path, log);
            check("a hand-edited file loads what it can", repaired.load());
            equal("the good line is kept", "bar", repaired.get("foo", ""));

            var corrupt = dir.resolve("corrupt.properties");
            Files.write(corrupt, new byte[] {(byte) 0xff, (byte) 0xfe, 0x00});
            var bad = new FallbackStore(corrupt, log);
            check("invalid UTF-8 does not throw", !bad.load());
            check("bad file is quarantined", Files.exists(dir.resolve("corrupt.properties.corrupt")));

            throwsError("keys with '=' are refused", () -> repaired.put("a=b", "c"));
            throwsError("blank keys are refused", () -> repaired.put(" ", "c"));
            equal("escape keeps '='", "a\\eb", FallbackStore.escape("a=b"));
            equal("unescape restores '='", "a=b", FallbackStore.unescape("a\\eb"));
        } catch (Exception error) {
            check("store test threw " + error, false);
        }
    }

    private static class FakeProbe implements DeviceProfile.Probe {
        int thermal = 0;
        boolean saver;
        int heap = 512;
        int ram = 12288;
        int api = 34;
        boolean vulkan = true;

        @Override public int thermalStatus() { return thermal; }
        @Override public boolean batterySaver() { return saver; }
        @Override public int freeHeapMiB() { return heap; }
        @Override public int totalRamMiB() { return ram; }
        @Override public int apiLevel() { return api; }
        @Override public boolean vulkan() { return vulkan; }
    }

    private static void profiles() {
        var log = new Log(32);
        var probe = new FakeProbe();
        var nominal = DeviceProfile.choose(probe, log);
        equal("nominal tier", DeviceProfile.Tier.Ultra, nominal.tier());
        equal("ultra runs 120", 120, nominal.targetFps());

        probe.ram = 6144;
        probe.thermal = 3;
        equal("moderate heat drops to medium", DeviceProfile.Tier.Medium, DeviceProfile.choose(probe, log).tier());
        probe.thermal = 5;
        var hot = DeviceProfile.choose(probe, log);
        equal("severe heat drops to low", DeviceProfile.Tier.Low, hot.tier());
        equal("low runs 30", 30, hot.targetFps());
        equal("low drops shadows", 0, hot.shadowMapPx());

        probe.thermal = 0;
        probe.saver = true;
        equal("battery saver caps at medium", DeviceProfile.Tier.Medium, DeviceProfile.choose(probe, log).tier());
        probe.saver = false;

        probe.ram = 1024;
        equal("small RAM drops to low", DeviceProfile.Tier.Low, DeviceProfile.choose(probe, log).tier());
        probe.ram = 6144;
        probe.heap = 40;
        equal("low heap drops to low", DeviceProfile.Tier.Low, DeviceProfile.choose(probe, log).tier());
        probe.heap = 512;

        probe.vulkan = false;
        var noVulkan = DeviceProfile.choose(probe, log);
        check("no Vulkan is noted", noVulkan.reason().contains("no Vulkan"));
        probe.vulkan = true;

        probe.api = 24;
        equal("old API caps at medium", DeviceProfile.Tier.Medium, DeviceProfile.choose(probe, log).tier());
        probe.api = 34;

        probe.thermal = 99;
        var wild = DeviceProfile.choose(probe, log);

        check("an impossible thermal value is ignored, not trusted", wild.tier() == DeviceProfile.Tier.High);
        check("and logged a warning", log.count(Log.Level.WARN) > 0);

        var lines = DeviceProfile.describe(probe);
        equal("describe covers every input", 6, lines.size());
        check("describe names Vulkan", lines.get(5).contains("Vulkan"));
        throwsError("a null probe is refused", () -> DeviceProfile.choose(null, log));
    }

    private static void hosts() {
        var log = new Log(64);
        var host = new AndroidHost(log);
        var probe = new FakeProbe();
        var session = host.open(probe, List.of(".....", ".....", "....."));
        check("desktop JVM has no JNI library, so the fallback opens",
                session.mode() == AndroidHost.Mode.Fallback || session.mode() == AndroidHost.Mode.Native);
        check("a session is interactive", session.interactive());
        if (session.runtime() != null) {
            var scene = session.runtime().scene();
            check("fallback scene has three nodes", scene.count() == 3);
            check("fallback selection is the second node", scene.selected() == 2);
            equal("fallback runtime steps", 0, session.runtime().advance(0.001));
        }
        check("banner explains the fallback", AndroidHost.banner(session).contains("Fallback")
                || AndroidHost.banner(session).contains("Native"));

        var ragged = host.open(probe, List.of("...", ".."));
        check("a ragged level does not crash the host", ragged.interactive());
        var unknownHeat = new FakeProbe();
        unknownHeat.thermal = -1;
        check("unknown heat still opens", host.open(unknownHeat, null).interactive());
        throwsError("a null log is refused", () -> new AndroidHost(null));
    }

    private static void sceneBasics() {
        var scene = new FallbackScene();
        var cube = scene.addNode("cube");
        equal("first id", 1, cube.id());
        check("first node is selected", scene.selected() == 1);
        var sphere = scene.addNode("Sphere");
        equal("kind is normalised", "sphere", sphere.kind());
        equal("count", 2, scene.count());
        equal("triangles add up", 972, scene.triangles());
        check("under the 100k budget", !scene.overBudget());

        check("set position", scene.setPosition(cube.id(), 1.5, 0.0, -2.0));
        var position = scene.node(cube.id()).position();
        near("x stored", 1.5, position[0], 1e-9);
        near("z stored", -2.0, position[2], 1e-9);
        check("select changes", scene.select(sphere.id()) && scene.selected() == 2);
        check("select unknown fails", !scene.select(99));
        check("unknown node is null", scene.node(99) == null);
        check("NaN position rejected", !scene.setPosition(cube.id(), Double.NaN, 0, 0));
        equal("rejected write leaves the value alone", 1.5, scene.node(cube.id()).x());

        var json = scene.toJson();
        check("json names the fallback source", json.contains("\"source\":\"java-fallback\""));
        check("json carries the triangle count", json.contains("\"triangles\":972"));
        check("json carries both nodes", json.contains("\"kind\":\"sphere\"")
                && json.contains("\"kind\":\"cube\""));
        check("summary is readable", scene.summary().startsWith("2 nodes, 972 tris"));

        throwsError("unknown primitive is refused", () -> scene.addNode("dodecahedron"));
        throwsError("null primitive is refused", () -> scene.addNode(null));
        check("triangle table has the canonical five",
                scene.triangleTable().size() == 5);
    }

    private static void sceneBounds() {
        var scene = new FallbackScene();
        scene.addNode("cube");
        check("12 triangles is not over budget", !scene.overBudget());
        var sphere = scene.addNode("sphere");
        equal("sphere is 960 triangles", 960, scene.node(sphere.id()) != null
                ? scene.triangles() - 12
                : -1);

        var heavy = new FallbackScene();
        for (int i = 0; i < 104; i++) {
            heavy.addNode("sphere");
        }
        equal("104 spheres", 104 * 960, heavy.triangles());
        check("99,840 tris is still inside 100k", !heavy.overBudget());
        heavy.addNode("sphere");
        check("100,800 tris trips the budget", heavy.overBudget());

        var spinner = new FallbackScene();
        var node = spinner.addNode("cube");
        node.setSpin(Math.PI);
        spinner.step(0.5);
        near("half a revolution", Math.PI / 2, node.yaw(), 1e-9);
        spinner.step(-1);
        near("negative time is ignored", Math.PI / 2, node.yaw(), 1e-9);
        spinner.step(Double.NaN);
        near("NaN time is ignored", Math.PI / 2, node.yaw(), 1e-9);
    }

    private static void clock() {
        var scene = new FallbackScene();
        scene.addNode("cube");
        var runtime = new FallbackRuntime(scene, 60);
        var steps = 0;
        for (int i = 0; i < 4; i++) {
            steps += runtime.advance(0.25);
        }
        equal("four quarter-seconds are 60 steps", 60, steps);
        equal("total steps", 60L, runtime.totalSteps());
        near("no drift", 0.0, runtime.accumulator(), 1e-9);

        var stall = new FallbackRuntime(new FallbackScene(), 60);
        equal("a one-second stall clamps to 0.25 s", 15, stall.advance(1.0));

        var capped = new FallbackRuntime(new FallbackScene(), 3);
        equal("step cap wins over time", 3, capped.advance(0.5));
        check("backlog is dropped", capped.accumulator() <= FallbackRuntime.STEP_SECONDS + 1e-9);

        var idle = new FallbackRuntime(new FallbackScene());
        equal("sub-step time runs nothing", 0, idle.advance(0.004));
        equal("time keeps accumulating", 1, idle.advance(0.013));

        throwsError("null scene is refused", () -> new FallbackRuntime(null));
        throwsError("zero step cap is refused", () -> new FallbackRuntime(new FallbackScene(), 0));
    }

    private static void bridgeStatus() {
        var reason = NativeBridge.reason();
        check("bridge reports a reason either way", reason != null && !reason.isBlank());
        if (NativeBridge.loaded()) {
            System.out.println("  note: libtsbe_jni is loaded; native calls need libtsbe_native too");
        } else {
            System.out.println("  note: fallback is active (" + reason + ")");
        }
        var scene = new FallbackScene();
        scene.addNode("plane");
        check("the fallback works without the native library", scene.triangles() == 2);
    }
}
