package com.empireledger.game;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.util.Log;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

import java.nio.ByteBuffer;

/**
 * Hosts the Rust/egui Studio screen on Android.
 *
 * The desktop build starts the native window instead of the webview when
 * {@code ui_host = "native"} is in editor_settings.json. Android has no second
 * process to start, so this plugin loads {@code libtsbe_native_ui.so} (built
 * from {@code tsbe-native-ui} with {@code --no-default-features --features jni})
 * and draws its frames into a view placed over the webview.
 *
 * The Rust side exposes six JNI functions, all on
 * {@code com.empireledger.game.TsbeNativeHost}; see
 * {@code _engine/TSBE/core-rust/crates/tsbe-native-ui/src/jni_bridge.rs}:
 *
 *   nativeCreate(width, height, title) -> long handle (0 on failure)
 *   nativeFrame(handle, width, height) -> byte[] RGBA, width*height*4
 *   nativeTouch(handle, x, y)          -> boolean (rail click or row hit)
 *   nativeDestroy(handle)              -> void
 *   nativeMemoryMb()                   -> double (process RSS, for the HUD)
 *   nativeLastError(handle)            -> String
 *
 * The screen is repainted at most 30 times a second, which keeps the CPU
 * rasteriser cool on a Mali-G57 phone while touches still respond on the next
 * vsync (a touch marks the loop dirty and asks for a frame immediately).
 */
@CapacitorPlugin(name = "TsbeNativeHost")
public class TsbeNativeHostPlugin extends Plugin {
    private static final String TAG = "TsbeNativeHost";
    /** Frames are requested no faster than this (30 fps). */
    private static final long FRAME_INTERVAL_MS = 33;

    private static boolean libraryTried = false;
    private static boolean libraryLoaded = false;

    private long handle = 0L;
    private TsbeNativeView overlay = null;
    private int frameWidth = 0;
    private int frameHeight = 0;

    private static native long nativeCreate(int width, int height, String title);
    private static native byte[] nativeFrame(long handle, int width, int height);
    private static native boolean nativeTouch(long handle, float x, float y);
    private static native void nativeDestroy(long handle);
    private static native double nativeMemoryMb();
    private static native String nativeLastError(long handle);

    private static synchronized boolean ensureLibrary() {
        if (!libraryTried) {
            libraryTried = true;
            try {
                System.loadLibrary("tsbe_native_ui");
                libraryLoaded = true;
            } catch (UnsatisfiedLinkError error) {
                Log.w(TAG, "native UI library is not packaged in this build", error);
            }
        }
        return libraryLoaded;
    }

    /** Reports whether this APK can show the native screen, and the app's RAM. */
    @PluginMethod
    public void available(PluginCall call) {
        JSObject result = new JSObject();
        boolean loaded = ensureLibrary();
        result.put("available", loaded);
        result.put("ramMb", loaded ? nativeMemoryMb() : 0.0);
        call.resolve(result);
    }

    /** Process RSS in MiB, for the viewport HUD's RAM figure. */
    @PluginMethod
    public void memoryMb(PluginCall call) {
        JSObject result = new JSObject();
        if (!ensureLibrary()) {
            result.put("ramMb", 0.0);
            call.resolve(result);
            return;
        }
        result.put("ramMb", nativeMemoryMb());
        call.resolve(result);
    }

    /**
     * Opens the native screen over the webview.
     *
     * Optional {@code width}/{@code height} call arguments override the
     * webview's pixel size (useful for a fixed-resolution capture). Resolves
     * with {@code {started, width, height}}; resolves {@code started:false}
     * with a {@code reason} when the library is absent or the host refused the
     * surface, so the JS side can keep the webview and say why.
     */
    @PluginMethod
    public void start(PluginCall call) {
        if (!ensureLibrary()) {
            JSObject result = new JSObject();
            result.put("started", false);
            result.put("reason", "libtsbe_native_ui.so is not packaged in this build");
            call.resolve(result);
            return;
        }
        final int width = call.getInt("width", 0) > 0 ? call.getInt("width", 0) : dp(1280);
        final int height = call.getInt("height", 0) > 0 ? call.getInt("height", 0) : dp(800);
        getActivity().runOnUiThread(() -> {
            JSObject result = new JSObject();
            try {
                if (overlay != null) {
                    stopOverlay();
                }
                long created = nativeCreate(width, height, "Stories of Empires");
                if (created == 0L) {
                    result.put("started", false);
                    result.put("reason", "the native screen refused a " + width + "x" + height + " surface");
                    call.resolve(result);
                    return;
                }
                frameWidth = width;
                frameHeight = height;
                TsbeNativeView view = new TsbeNativeView(width, height);
                ViewGroup root = getActivity().findViewById(android.R.id.content);
                FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
                root.addView(view, params);
                handle = created;
                overlay = view;
                view.begin();
                result.put("started", true);
                result.put("width", width);
                result.put("height", height);
                call.resolve(result);
            } catch (RuntimeException error) {
                Log.e(TAG, "could not start the native screen", error);
                result.put("started", false);
                result.put("reason", String.valueOf(error.getMessage()));
                call.resolve(result);
            }
        });
    }

    /** Removes the native view and frees the Rust host. Safe to call twice. */
    @PluginMethod
    public void stop(PluginCall call) {
        getActivity().runOnUiThread(() -> {
            stopOverlay();
            JSObject result = new JSObject();
            result.put("stopped", true);
            call.resolve(result);
        });
    }

    private void stopOverlay() {
        if (overlay != null) {
            overlay.stop();
            ViewGroup parent = (ViewGroup) overlay.getParent();
            if (parent != null) {
                parent.removeView(overlay);
            }
            overlay = null;
        }
        if (handle != 0L) {
            nativeDestroy(handle);
            handle = 0L;
        }
    }

    private int dp(int value) {
        return Math.round(value * getActivity().getResources().getDisplayMetrics().density);
    }

    /**
     * One full-screen view: holds the RGBA bitmap, blits the Rust frame into it,
     * maps touches back to frame pixels and keeps the repaint loop alive while
     * attached to a window.
     */
    private final class TsbeNativeView extends View {
        private final int width;
        private final int height;
        private final Bitmap bitmap;
        private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
        private final Rect src = new Rect(0, 0, width, height);
        private final Rect dst = new Rect();
        private long lastFrameAt = 0L;
        private boolean running = false;

        private final Runnable tick = new Runnable() {
            @Override
            public void run() {
                if (!running) return;
                long now = android.os.SystemClock.uptimeMillis();
                if (now - lastFrameAt >= FRAME_INTERVAL_MS) {
                    lastFrameAt = now;
                    if (drawFrame()) {
                        invalidate();
                    }
                }
                postOnAnimation(this);
            }
        };

        TsbeNativeView(int width, int height) {
            super(TsbeNativeHostPlugin.this.getContext());
            this.width = width;
            this.height = height;
            // RGBA_8888 stores bytes R,G,B,A in memory, which is exactly what
            // `nativeFrame` returns, so the copy needs no per-pixel loop.
            this.bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.RGBA_8888);
            setFocusable(true);
        }

        void begin() {
            running = true;
            postOnAnimation(tick);
        }

        void stop() {
            running = false;
            removeCallbacks(tick);
        }

        /** Copies one Rust frame into the bitmap. False when nothing was drawn. */
        private boolean drawFrame() {
            long current = handle;
            if (current == 0L) return false;
            byte[] pixels = nativeFrame(current, width, height);
            if (pixels == null || pixels.length != width * height * 4) return false;
            bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels));
            return true;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            dst.set(0, 0, getWidth(), getHeight());
            canvas.drawBitmap(bitmap, src, dst, paint);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            if (event.getActionMasked() != MotionEvent.ACTION_DOWN) {
                return true;
            }
            long current = handle;
            if (current == 0L || getWidth() == 0 || getHeight() == 0) {
                return true;
            }
            // View pixels -> frame pixels, so a scaled blit still hits the row.
            float fx = event.getX() * width / getWidth();
            float fy = event.getY() * height / getHeight();
            boolean hit = nativeTouch(current, fx, fy);
            if (hit) {
                lastFrameAt = 0L; // repaint on the very next vsync
            }
            return true;
        }

        @Override
        protected void onDetachedFromWindow() {
            stop();
            super.onDetachedFromWindow();
        }
    }
}
