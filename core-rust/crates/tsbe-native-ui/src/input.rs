//! Pointer and key rules shared by every native surface.
//!
//! The X11 window and the Android JNI host both hit the same rail slots and
//! hierarchy rows, so the rules live here once instead of being copied into
//! each platform. Pure functions: no display, no JNI, unit-tested.

use crate::host::NativeHost;
use crate::shell::Page;

/// First rail button's top edge, below the 44 px top bar.
const RAIL_TOP: f32 = 52.0;
/// Vertical pitch between rail buttons.
const RAIL_PITCH: f32 = 40.0;
/// The rail is 48 px wide; anything at or right of it is the hierarchy list.
const RAIL_WIDTH: u16 = 48;

/// Which action a pointer or key event maps to. Pure, so it is testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiInput {
    /// Close the native window (Escape, q).
    Close,
    /// Move to the next page (Tab, m).
    NextPage,
    /// Move to the previous page (Shift).
    PreviousPage,
    /// Pointer press at surface pixel `(x, y)`.
    Click { x: u16, y: u16 },
    /// Surface resize request.
    Resize { width: u16, height: u16 },
    /// Key or event with no binding.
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
    if x < RAIL_WIDTH {
        // The rail: three 32 px buttons starting at RAIL_TOP.
        let slot = (f32::from(y) - RAIL_TOP) / RAIL_PITCH;
        let page = match slot.floor() as i32 {
            0 => Some(Page::Scene),
            1 => Some(Page::Materials),
            2 => Some(Page::Log),
            _ => None,
        };
        let Some(page) = page else {
            return false;
        };
        shell.page = page;
        return true;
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
