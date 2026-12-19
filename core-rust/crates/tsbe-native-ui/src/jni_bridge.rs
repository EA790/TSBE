//! Android entry points: the same egui screen, drawn for a `SurfaceView`.
//!
//! Android has no X11 and no desktop window, so the native screen is exposed
//! as a handful of JNI functions on `com.empireledger.game.TsbeNativeHost`.
//! The Java plugin ([`android/.../TsbeNativeHostPlugin.java`]) owns the Android
//! view, asks Rust for a frame on every vsync, blits the RGBA bytes into a
//! bitmap, and forwards touches back with [`Java_com_empireledger_game_TsbeNativeHost_nativeTouch`].
//!
//! Why bytes instead of an EGL surface: the painter is a software rasteriser
//! with no GL dependency (`paint.rs`), so the identical code path that passes
//! screenshot tests on CI draws on the phone too. A 1280×800 frame is one
//! `byte[]` allocation per vsync; the plugin reuses its bitmap and only asks
//! for a new frame at most 30 times a second.
//!
//! This module is compiled for the host too (`cargo test --features jni`), so
//! the handle rules — null handle, resize, touch scaling — are covered without
//! a device. The Android cross-compile itself needs the NDK (`cargo ndk`), see
//! `docs/ARCHITECTURE.md`.

use jni::objects::{JClass, JString};
use jni::sys::{jbyteArray, jboolean, jdouble, jfloat, jint, jlong, jstring};
use jni::JNIEnv;

use crate::host::NativeHost;
use crate::input::apply_click;
use crate::memory::process_ram_mb;
use tsbe_studio::studio_session::Session;

/// Smallest surface the shell can lay out legibly; mirrors `NativeHost::open`.
const MIN_WIDTH: usize = 240;
const MIN_HEIGHT: usize = 180;
/// Upper bound so a bogus `Int` from Java cannot ask for a gigabyte of pixels.
const MAX_DIMENSION: usize = 4096;

/// What the Java caller holds as a `long`. A raw pointer to this box.
pub struct AndroidHost {
    host: NativeHost,
    width: usize,
    height: usize,
}

impl AndroidHost {
    fn new(width: usize, height: usize, title: &str) -> Result<AndroidHost, String> {
        let session = Session::new_project(title);
        let host = NativeHost::open(session, width, height).map_err(|error| error.to_string())?;
        Ok(AndroidHost { host, width, height })
    }

    /// The latest frame as RGBA bytes, repainted when the surface size changed.
    fn frame(&mut self, width: usize, height: usize) -> Result<&[u8], String> {
        let width = width.clamp(MIN_WIDTH, MAX_DIMENSION);
        let height = height.clamp(MIN_HEIGHT, MAX_DIMENSION);
        if width != self.width || height != self.height {
            self.host
                .frame(width, height)
                .map_err(|error| error.to_string())?;
            self.width = width;
            self.height = height;
        }
        Ok(&self.host.last_frame().pixels)
    }

    /// A touch in surface pixels. The Java side scales the view's pixels to
    /// the frame it asked for, so x/y are already in the frame's coordinates.
    fn touch(&mut self, x: f32, y: f32) -> bool {
        // `width` and `height` are clamped to at least the minimum surface, so
        // the clamp bounds are always ordered and `clamp` cannot panic.
        let px = x.clamp(0.0, self.width as f32 - 1.0).round() as u16;
        let py = y.clamp(0.0, self.height as f32 - 1.0).round() as u16;
        apply_click(&mut self.host, px, py)
    }
}

fn dim(value: jint, fallback: usize) -> usize {
    if value <= 0 {
        fallback
    } else {
        value as usize
    }
}

/// Boxes null. Java uses `0` for "no host", so the check is one comparison.
fn host_of<'a>(handle: jlong) -> Option<&'a mut AndroidHost> {
    if handle == 0 {
        None
    } else {
        // SAFETY: handles only come from `nativeCreate`, which hands out a
        // `Box::into_raw` pointer; `nativeDestroy` consumes it exactly once and
        // the plugin calls neither concurrently (both run on the UI thread).
        Some(unsafe { &mut *(handle as *mut AndroidHost) })
    }
}

fn read_java_string(env: &mut JNIEnv<'_>, text: &JString<'_>) -> String {
    if text.is_null() {
        return String::new();
    }
    env.get_string(text)
        .map(|value| value.into())
        .unwrap_or_default()
}

/// `static native long nativeCreate(int width, int height, String title);`
///
/// Returns `0` when the surface is too small or the first paint fails; the
/// plugin then leaves the webview in place and reports the reason.
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeCreate<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    width: jint,
    height: jint,
    title: JString<'local>,
) -> jlong {
    let title = read_java_string(&mut env, &title);
    let title = if title.trim().is_empty() {
        "Stories of Empires"
    } else {
        title.as_str()
    };
    let width = dim(width, 1280);
    let height = dim(height, 800);
    match AndroidHost::new(width, height, title) {
        Ok(host) => Box::into_raw(Box::new(host)) as jlong,
        Err(_) => 0,
    }
}

/// `static native byte[] nativeFrame(long handle, int width, int height);`
///
/// RGBA bytes, `width * height * 4` long, or an empty array when the handle is
/// stale or the paint failed.
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeFrame<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    width: jint,
    height: jint,
) -> jbyteArray {
    let empty = || match env.new_byte_array(0) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    };
    let Some(host) = host_of(handle) else {
        return empty();
    };
    let width = dim(width, host.width);
    let height = dim(height, host.height);
    let pixels = match host.frame(width, height) {
        Ok(pixels) => pixels,
        Err(_) => return empty(),
    };
    match env.byte_array_from_slice(pixels) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `static native boolean nativeTouch(long handle, float x, float y);`
///
/// True when the touch hit a rail slot or a hierarchy row.
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeTouch<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    match host_of(handle) {
        Some(host) => host.touch(x, y) as jboolean,
        None => 0,
    }
}

/// `static native void nativeDestroy(long handle);`
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeDestroy<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: the pointer came from `Box::into_raw` in `nativeCreate` and
        // has not been destroyed (the Java side clears its handle after this).
        drop(unsafe { Box::from_raw(handle as *mut AndroidHost) });
    }
}

/// `static native double nativeMemoryMb();`
///
/// Process RSS for the HUD, same reading as the desktop command. The webview
/// HUD calls this through the Capacitor plugin and adds the JS heap.
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeMemoryMb<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jdouble {
    process_ram_mb()
}

/// `static native String nativeLastError();`
///
/// The host's last shell error, or an empty string. Handy in logcat when a
/// save or selection is refused.
#[no_mangle]
pub extern "system" fn Java_com_empireledger_game_TsbeNativeHost_nativeLastError<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jstring {
    let message = host_of(handle)
        .and_then(|host| host.host.shell().last_error().map(str::to_owned))
        .unwrap_or_default();
    match env.new_string(message) {
        Ok(text) => text.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_paints_and_resizes_through_its_handle() {
        let mut host = AndroidHost::new(480, 320, "JNI").expect("host opens");
        let first = host.frame(480, 320).expect("frame").to_vec();
        assert_eq!(first.len(), 480 * 320 * 4);
        // A resize repaints at the new size; the dimensions are clamped up to
        // the legible minimum rather than refusing a small view.
        let tiny = host.frame(10, 10).expect("tiny frame is clamped");
        assert_eq!(tiny.len(), MIN_WIDTH * MIN_HEIGHT * 4);
        let large = host.frame(800, 600).expect("large frame");
        assert_eq!(large.len(), 800 * 600 * 4);
        assert!(process_ram_mb() > 0.0, "process RSS is available to JNI");
    }

    #[test]
    fn touches_hit_the_rail_and_are_clamped_to_the_frame() {
        let mut host = AndroidHost::new(480, 320, "Touch").expect("host opens");
        assert!(host.touch(12.0, 58.0), "the first rail slot is forward");
        assert!(!host.touch(-50.0, -50.0), "negative coordinates never panic");
        assert!(!host.touch(9999.0, 9999.0), "far outside selects nothing");
    }

    #[test]
    fn null_handles_are_ignored_not_dereferenced() {
        assert!(host_of(0).is_none(), "Java's null handle never reaches a pointer");
    }
}
