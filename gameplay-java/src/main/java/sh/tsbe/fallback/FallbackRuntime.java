package sh.tsbe.fallback;

/**
 * Fixed-timestep driver for the fallback preview. Mirrors the C# FixedClock and
 * the Rust loop: 60 Hz steps, a 0.25 s catch-up clamp and a hard step cap, so a
 * slow device slows the animation rather than replaying a backlog.
 */
public final class FallbackRuntime {
    public static final double STEP_SECONDS = 1.0 / 60.0;

    private final FallbackScene scene;
    private final int maxStepsPerAdvance;
    private double accumulator;
    private long totalSteps;

    public FallbackRuntime(FallbackScene scene) {
        this(scene, 5);
    }

    public FallbackRuntime(FallbackScene scene, int maxStepsPerAdvance) {
        if (scene == null) {
            throw new IllegalArgumentException("scene is required");
        }
        if (maxStepsPerAdvance < 1) {
            throw new IllegalArgumentException("maxStepsPerAdvance must be positive");
        }
        this.scene = scene;
        this.maxStepsPerAdvance = maxStepsPerAdvance;
    }

    public int advance(double elapsedSeconds) {
        if (!(elapsedSeconds > 0) || !Double.isFinite(elapsedSeconds)) {
            return 0;
        }
        accumulator += Math.min(elapsedSeconds, 0.25);
        var steps = 0;
        while (accumulator >= STEP_SECONDS && steps < maxStepsPerAdvance) {
            accumulator -= STEP_SECONDS;
            scene.step(STEP_SECONDS);
            steps++;
            totalSteps++;
        }
        if (steps == maxStepsPerAdvance) {
            accumulator = Math.min(accumulator, STEP_SECONDS);
        }
        return steps;
    }

    public double accumulator() {
        return accumulator;
    }

    public long totalSteps() {
        return totalSteps;
    }

    public FallbackScene scene() {
        return scene;
    }
}
