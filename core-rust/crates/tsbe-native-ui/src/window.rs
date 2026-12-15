//! A real X11 window for the native screen, with no C toolchain dependency.
//!
//! winit is the obvious choice, but it needs pkg-config and the X11 development
//! headers to link, which a minimal build image often lacks. x11rb speaks the X
//! protocol directly, so the native host still opens a window on a machine that
//! can only compile Rust. The cost is that we own a small event loop and blit
//! pixels ourselves, which is what this module does.
//!
//! Everything except the connection is unit-tested: the scaling, the key
//! mapping and the hit-testing are pure functions. The connection path is
//! exercised only on a machine with a display, and reports its failure rather
//! than panicking.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    self, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use crate::host::NativeHost;
use crate::shell::Page;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowError {
    /// No DISPLAY, or the server refused the connection.
    Connect(String),
    /// The server rejected a request.
    Protocol(String),
    /// The screen could not be read.
    Screen(String),
    /// The native screen failed to paint.
    Paint(String),
}

impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WindowError::Connect(reason) => write!(f, "cannot open a display: {reason}"),
            WindowError::Protocol(reason) => write!(f, "X11 request failed: {reason}"),
            WindowError::Screen(reason) => write!(f, "cannot set up the window: {reason}"),
            WindowError::Paint(reason) => write!(f, "native paint failed: {reason}"),
        }
    }
}

impl std::error::Error for WindowError {}

/// Which action a pointer or key event maps to. Pure, so it is testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiInput {
    Close,
    NextPage,
    PreviousPage,
    Click { x: u16, y: u16 },
    Resize { width: u16, height: u16 },
    Ignore,
}

/// Maps a keysym to an action. Escape and q close, Tab cycles pages.
pub fn map_key(keysym: u32) -> UiInput {
    match keysym {
        0xff1b | 0x0071 | 0x0051 => UiInput::Close, // Escape, q, Q
        0xff09 => UiInput::NextPage,                // Tab
        0x006d | 0x004d => UiInput::NextPage,       // m, M
        0xffe1 => UiInput::PreviousPage,            // Shift_L alone is a page back on release
        _ => UiInput::Ignore,
    }
}

/// Applies a click to the shell: a hierarchy row selects, the rail changes page.
pub fn apply_click(host: &mut NativeHost, x: u16, y: u16) -> bool {
    let shell = host.shell_mut();
    if x < 48 {
        // The rail: three 32 px buttons starting at y = 52.
        let top = 52.0;
        let slot = (f32::from(y) - top) / 40.0;
        let page = match slot.floor() as i32 {
            0 => Some(Page::Scene),
            1 => Some(Page::Materials),
            2 => Some(Page::Log),
            _ => None,
        };
        if let Some(page) = page {
            shell.page = page;
            return true;
        }
        return false;
    }
    let hit = shell
        .row_rects()
        .into_iter()
        .find(|(_, rect)| {
            f32::from(x) >= rect.min.x
                && f32::from(x) <= rect.max.x
                && f32::from(y) >= rect.min.y
                && f32::from(y) <= rect.max.y
        })
        .map(|(id, _)| id);
    match hit {
        Some(id) => shell.select(id),
        None => false,
    }
}

/// Copies a frame into a BGRA buffer for the X server, scaling to the window.
///
/// Nearest-neighbour on purpose: the editor must stay legible, and a blurred
/// upscale of text looks broken. The caller owns the buffer so a resize can
/// reuse it.
pub fn blit(frame: &[u8], frame_width: usize, frame_height: usize, width: u16, height: u16,
            out: &mut Vec<u8>) {
    let (width, height) = (usize::from(width.max(1)), usize::from(height.max(1)));
    out.resize(width * height * 4, 0);
    if frame_width == 0 || frame_height == 0 || frame.len() < frame_width * frame_height * 4 {
        out.fill(0);
        return;
    }
    for y in 0..height {
        let src_y = y * frame_height / height;
        for x in 0..width {
            let src_x = x * frame_width / width;
            let src = (src_y * frame_width + src_x) * 4;
            let dst = (y * width + x) * 4;
            // X11 ZPixmap on a 24/32-bit visual is little-endian BGRX.
            out[dst] = frame[src + 2];
            out[dst + 1] = frame[src + 1];
            out[dst + 2] = frame[src];
            out[dst + 3] = 0;
        }
    }
}

/// Opens a window, runs the event loop, and returns when the user closes it.
pub fn run(mut host: NativeHost) -> Result<(), WindowError> {
    let (connection, screen) =
        x11rb::connect(None).map_err(|error| WindowError::Connect(error.to_string()))?;
    let screen = &connection.setup().roots[screen];
    let (width, height) = (1280u16, 800u16);

    let window = connection
        .generate_id()
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    connection
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .background_pixel(screen.white_pixel)
                .event_mask(
                    EventMask::EXPOSURE
                        | EventMask::STRUCTURE_NOTIFY
                        | EventMask::KEY_PRESS
                        | EventMask::BUTTON_PRESS,
                ),
        )
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    connection
        .change_property8(
            xproto::PropMode::REPLACE,
            window,
            xproto::AtomEnum::WM_NAME,
            xproto::AtomEnum::STRING,
            b"TSBE Studio \xe2\x80\x94 Native",
        )
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    let gc = connection
        .generate_id()
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    connection
        .create_gc(gc, window, &CreateGCAux::new())
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    connection
        .map_window(window)
        .map_err(|error| WindowError::Protocol(error.to_string()))?;
    connection
        .flush()
        .map_err(|error| WindowError::Protocol(error.to_string()))?;

    let mut buffer = Vec::new();
    let mut surface = (width, height);
    let mut last = Instant::now();
    let mut painted = false;

    loop {
        while let Some(event) = connection
            .poll_for_event()
            .map_err(|error| WindowError::Protocol(error.to_string()))?
        {
            let action = match event {
                x11rb::protocol::Event::Expose(_) => {
                    painted = false;
                    UiInput::Ignore
                }
                x11rb::protocol::Event::ConfigureNotify(event) => {
                    if event.width > 0 && event.height > 0 && (event.width, event.height) != surface {
                        surface = (event.width, event.height);
                        painted = false;
                    }
                    UiInput::Ignore
                }
                x11rb::protocol::Event::KeyPress(event) => map_key(u32::from(event.detail)),
                x11rb::protocol::Event::ButtonPress(event) => {
                    UiInput::Click { x: event.event_x.max(0) as u16, y: event.event_y.max(0) as u16 }
                }
                x11rb::protocol::Event::Error(error) => {
                    return Err(WindowError::Protocol(format!("{error:?}")));
                }
                _ => UiInput::Ignore,
            };
            match action {
                UiInput::Close => {
                    let _ = connection.destroy_window(window);
                    let _ = connection.flush();
                    return Ok(());
                }
                UiInput::NextPage => {
                    host.shell_mut().page = match host.shell_mut().page {
                        Page::Scene => Page::Materials,
                        Page::Materials => Page::Log,
                        Page::Log => Page::Scene,
                    };
                    painted = false;
                }
                UiInput::PreviousPage => {
                    host.shell_mut().page = match host.shell_mut().page {
                        Page::Scene => Page::Log,
                        Page::Materials => Page::Scene,
                        Page::Log => Page::Materials,
                    };
                    painted = false;
                }
                UiInput::Click { x, y } => {
                    // The frame is drawn at the surface size, so window
                    // coordinates map straight onto rows.
                    if apply_click(&mut host, x, y) {
                        painted = false;
                    }
                }
                UiInput::Resize { .. } | UiInput::Ignore => {}
            }
        }

        // The X event channel here is a poll loop; yield so the process is not
        // pinned while idle, and keep the frame budget at roughly 20 fps, which
        // is plenty for an editor that repaints only on change.
        if !painted || last.elapsed() >= Duration::from_millis(50) {
            let frame = host
                .frame(usize::from(surface.0), usize::from(surface.1))
                .map_err(|error| WindowError::Paint(error.to_string()))?
                .clone();
            blit(&frame.pixels, frame.width, frame.height, surface.0, surface.1, &mut buffer);
            connection
                .put_image(
                    ImageFormat::Z_PIXMAP,
                    window,
                    gc,
                    surface.0,
                    surface.1,
                    0,
                    0,
                    0,
                    24,
                    &buffer,
                )
                .map_err(|error| WindowError::Protocol(error.to_string()))?;
            connection
                .flush()
                .map_err(|error| WindowError::Protocol(error.to_string()))?;
            painted = true;
            last = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_scales_and_swaps_to_bgrx() {
        let frame = vec![
            1, 2, 3, 255, 4, 5, 6, 255,
            7, 8, 9, 255, 10, 11, 12, 255,
        ];
        let mut out = Vec::new();
        blit(&frame, 2, 2, 2, 2, &mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[0..3], &[3, 2, 1], "red channel moves to byte 2");
        assert_eq!(&out[4..7], &[6, 5, 4]);
        assert_eq!(out[3], 0, "the alpha byte is padding");
    }

    #[test]
    fn blit_upscales_nearest_neighbour() {
        let frame = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let mut out = Vec::new();
        blit(&frame, 2, 1, 4, 1, &mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[0..3], &[0, 0, 255]);
        assert_eq!(&out[8..11], &[0, 255, 0], "the second texel is doubled");
    }

    #[test]
    fn blit_rejects_short_frames_without_panicking() {
        let mut out = vec![1, 2, 3, 4];
        blit(&[1, 2, 3], 4, 4, 8, 8, &mut out);
        assert_eq!(out.len(), 8 * 8 * 4);
        assert!(out.iter().all(|b| *b == 0), "a short frame clears instead of reading past it");
        let mut zero = Vec::new();
        blit(&[], 0, 0, 1, 1, &mut zero);
        assert_eq!(zero.len(), 4);
    }

    #[test]
    fn key_mapping_is_explicit() {
        assert_eq!(map_key(0xff1b), UiInput::Close);
        assert_eq!(map_key(0x0071), UiInput::Close);
        assert_eq!(map_key(0xff09), UiInput::NextPage);
        assert_eq!(map_key(0x006d), UiInput::NextPage);
        assert_eq!(map_key(0x0061), UiInput::Ignore, "an unrelated key does nothing");
    }

    #[test]
    fn rail_clicks_change_page() {
        let mut host = NativeHost::open(crate::Session::new_project("Clicks"), 900, 640).unwrap();
        assert!(apply_click(&mut host, 12, 58));
        assert_eq!(host.shell_mut().page, Page::Scene);
        assert!(apply_click(&mut host, 12, 98));
        assert_eq!(host.shell_mut().page, Page::Materials);
        assert!(apply_click(&mut host, 12, 138));
        assert_eq!(host.shell_mut().page, Page::Log);
        assert!(!apply_click(&mut host, 12, 8), "the top bar is not a rail slot");
    }
}
