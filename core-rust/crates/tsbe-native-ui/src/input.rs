//! Pointer and key rules shared by every native surface.
//!
//! The X11 window and the Android JNI host both hit the same rail slots and
//! hierarchy rows, so the rules live here once instead of being copied into
//! each platform. Pure functions: no display, no JNI, unit-tested.

use crate::host::NativeHost;
use crate::shell::Page;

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
