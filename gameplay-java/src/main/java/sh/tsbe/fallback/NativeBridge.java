package sh.tsbe.fallback;

/**
 * JNI surface for the Rust native library. The shim in {@code jni/tsbe_jni.c}
 * forwards each method to the matching {@code tsbe_*} symbol, so this class
 * holds no simulation logic.
 *
 * <p>Loading is allowed to fail: a 32-bit device or a build without the Rust
 * library must still open the editor, which is what {@link FallbackScene} is
 * for. Call {@link #loaded()} before touching a native method.
 */
public final class NativeBridge {
    private static final boolean LOADED;
    private static final String REASON;

    static {
        boolean loaded = false;
        String reason;
        try {
            System.loadLibrary("tsbe_jni");
            loaded = true;
            reason = "libtsbe_jni loaded";
        } catch (UnsatisfiedLinkError error) {
            reason = "libtsbe_jni is not on java.library.path: " + error.getMessage();
        }
        LOADED = loaded;
        REASON = reason;
    }

    private NativeBridge() {
    }

    public static boolean loaded() {
        return LOADED;
    }

    public static String reason() {
        return REASON;
    }

    public static native void workerStart();

    public static native long submitNavMeshPath(
            String rows, float fromX, float fromZ, float toX, float toZ);

    /** Null while the worker is still busy. */
    public static native String takeJson(long job);

    public static native String waitJson(long job);

    public static native String runNow(String kind);
}
