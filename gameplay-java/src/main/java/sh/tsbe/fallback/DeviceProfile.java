package sh.tsbe.fallback;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Chooses a quality tier from measured device conditions.
 *
 * <p>Every input comes from a {@link Probe}, which the Android host fills from
 * the platform and the tests fill with explicit values. No call here touches
 * android.* directly, so the decision is unit-testable and cannot throw on a
 * device that reports a surprising value.
 *
 * <p>Fallback order is deliberate: heat first, then battery saver, then memory.
 * A hot phone gains more from dropping resolution than from dropping shadows,
 * and a user's battery-saver choice must not be overridden by a probe.
 */
public final class DeviceProfile {
    public enum Tier { Low, Medium, High, Ultra }

    /** Everything the profile needs. Unknown values must be -1, not zero. */
    public interface Probe {
        /** Thermal status 0..6 (Android THERMAL_STATUS_*), or -1 if unknown. */
        int thermalStatus();

        /** True when the system is in battery saver. */
        boolean batterySaver();

        /** Free heap in MiB, or -1 if unknown. */
        int freeHeapMiB();

        /** Total RAM in MiB, or -1 if unknown. */
        int totalRamMiB();

        /** API level, or 0 if unknown. */
        int apiLevel();

        /** Vulkan supported, as reported by the platform feature flag. */
        boolean vulkan();
    }

    public record Decision(Tier tier, int targetFps, int shadowMapPx, String reason) {
        public boolean softwareFallback() {
            return tier == Tier.Low;
        }
    }

    private DeviceProfile() {
    }

    public static Decision choose(Probe probe, Log log) {
        if (probe == null) {
            throw new IllegalArgumentException("probe is required");
        }
        var reason = new StringBuilder();
        var tier = Tier.High;

        var thermal = probe.thermalStatus();
        if (thermal < -1 || thermal > 6) {
            // Out of range is a broken vendor value, not a hot device. Treating
            // it as "severe" would pin every such phone to the lowest tier.
            log.warn("device", "thermal status " + thermal + " is outside 0..6; ignoring it");
            thermal = -1;
        }
        if (thermal >= 4) {
            tier = Tier.Low;
            reason.append("thermal ").append(thermal).append(" (severe); ");
        } else if (thermal == 3) {
            tier = Tier.Medium;
            reason.append("thermal 3 (moderate); ");
        }

        if (probe.batterySaver() && tier.ordinal() > Tier.Medium.ordinal()) {
            tier = Tier.Medium;
            reason.append("battery saver; ");
        }

        var ram = probe.totalRamMiB();
        if (ram > 0 && ram < 2048 && tier.ordinal() > Tier.Low.ordinal()) {
            tier = Tier.Low;
            reason.append("only ").append(ram).append(" MiB RAM; ");
        } else if (ram >= 8192 && tier == Tier.High) {
            tier = Tier.Ultra;
            reason.append("8 GiB or more RAM; ");
        }

        var heap = probe.freeHeapMiB();
        if (heap >= 0 && heap < 96) {
            tier = Tier.Low;
            reason.append("only ").append(heap).append(" MiB heap free; ");
        }

        if (!probe.vulkan()) {
            reason.append("no Vulkan; software path; ");
        }
        if (probe.apiLevel() > 0 && probe.apiLevel() < 26) {
            reason.append("API ").append(probe.apiLevel()).append(" below 26; ");
            if (tier.ordinal() > Tier.Medium.ordinal()) {
                tier = Tier.Medium;
            }
        }

        var fps = switch (tier) {
            case Low -> 30;
            case Medium -> 45;
            case High -> 60;
            case Ultra -> 120;
        };
        var shadow = switch (tier) {
            case Low -> 0;
            case Medium -> 512;
            case High -> 1024;
            case Ultra -> 2048;
        };
        var summary = reason.length() == 0 ? "nominal" : reason.toString().trim();
        log.info("device", String.format(Locale.ROOT, "tier %s, %d fps, %d px shadows: %s",
                tier, fps, shadow, summary));
        return new Decision(tier, fps, shadow, summary);
    }

    /** Turns a probe result into a readable list for the settings screen. */
    public static List<String> describe(Probe probe) {
        var lines = new ArrayList<String>();
        lines.add("API level: " + (probe.apiLevel() > 0 ? probe.apiLevel() : "unknown"));
        lines.add("RAM: " + (probe.totalRamMiB() > 0 ? probe.totalRamMiB() + " MiB" : "unknown"));
        lines.add("Free heap: " + (probe.freeHeapMiB() >= 0 ? probe.freeHeapMiB() + " MiB" : "unknown"));
        lines.add("Thermal: " + (probe.thermalStatus() >= 0 ? probe.thermalStatus() : "unknown"));
        lines.add("Battery saver: " + (probe.batterySaver() ? "on" : "off"));
        lines.add("Vulkan: " + (probe.vulkan() ? "yes" : "no"));
        return lines;
    }
}
