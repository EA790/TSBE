package sh.tsbe.fallback;

import java.util.List;

/**
 * The Android entry point's decision layer, kept free of android.* types so it
 * can be tested on a desktop JVM.
 *
 * <p>Order matters. The native core is preferred when its library is present;
 * otherwise the fallback scene opens with a warning banner. A failure to start
 * the native worker is not fatal, and a failure inside the fallback is reported
 * instead of being retried in a loop that would spin the battery flat.
 */
public final class AndroidHost {
    public enum Mode { Native, Fallback, Broken }

    public record Session(Mode mode, String detail, FallbackRuntime runtime) {
        public boolean interactive() {
            return mode != Mode.Broken;
        }
    }

    private final Log log;

    public AndroidHost(Log log) {
        if (log == null) {
            throw new IllegalArgumentException("log is required");
        }
        this.log = log;
    }

    /**
     * Opens the editor. Never throws: a host that cannot start must show an
     * error screen, not kill the process.
     */
    public Session open(DeviceProfile.Probe probe, List<String> levelRows) {
        var decision = DeviceProfile.choose(probe, log);
        log.info("host", "quality " + decision.tier() + " (" + decision.reason() + ")");

        if (NativeBridge.loaded()) {
            try {
                NativeBridge.workerStart();
                log.info("host", "native worker started");
                return new Session(Mode.Native, "Rust core via JNI", null);
            } catch (RuntimeException | UnsatisfiedLinkError error) {
                log.error("host", "native start failed: " + error.getMessage());
            }
        } else {
            log.warn("host", NativeBridge.reason());
        }

        try {
            var scene = new FallbackScene();
            var grid = NavGrid(levelRows);
            var start = new FallbackRuntime(scene);
            for (var item : List.of("cube", "cube", "plane")) {
                scene.addNode(item);
            }
            scene.select(2);
            log.info("host", "fallback scene: " + scene.summary() + ", " + grid);
            return new Session(Mode.Fallback, "Java fallback: " + NativeBridge.reason(), start);
        } catch (RuntimeException error) {
            log.error("host", "fallback failed: " + error.getMessage());
            return new Session(Mode.Broken, "no renderer available", null);
        }
    }

    private static String NavGrid(List<String> rows) {
        if (rows == null || rows.isEmpty()) {
            return "no level";
        }
        var width = rows.get(0).length();
        for (var row : rows) {
            if (row.length() != width) {
                return "level rejected: not rectangular";
            }
        }
        return rows.size() + "×" + width + " level";
    }

    /** Message for the banner the fallback UI shows above the viewport. */
    public static String banner(Session session) {
        if (session == null) {
            return "No session";
        }
        return switch (session.mode()) {
            case Native -> "Native";
            case Fallback -> "Fallback preview — native core unavailable";
            case Broken -> "Renderer unavailable — see the log";
        };
    }
}
