//! The native Studio screen, drawn with egui's tessellator and our own
//! software painter.
//!
//! Why egui without a window: the Studio must open on a device with a GPU and
//! a compositor, but the same screen must also be inspectable in CI, in a
//! screenshot test, and on a developer machine with no display. Splitting the
//! immediate-mode description (egui) from the presentation (this crate's
//! painter) keeps one layout for both. The windowed host supplies a GL context
//! and uploads [`NativeFrame::pixels`]; the headless path just returns them.
//!
//! The rules the screen obeys are the shell's: one neutral dark theme, 4 px
//! radii, a 44 px top bar, an icon rail, flat surfaces and a 2 px accent used
//! only for focus, selection and the primary action.

mod host;
pub mod input;
#[cfg(feature = "jni")]
pub mod jni_bridge;
pub mod launch;
pub mod memory;
mod paint;
mod shell;
mod theme;
mod view;
#[cfg(all(feature = "x11", not(target_os = "android")))]
pub mod window;

pub use host::{start_host, HostChoice, HostError, NativeHost};
pub use launch::{launch_plan, HostPlan, LaunchError};
pub use paint::{PaintStats, Texture};
pub use shell::{NativeFrame, NativeShell, Page};
pub use theme::Theme;
pub use view::{Inspector, NodeRow, StudioView};

/// Re-exported so a host binary can build a scene without depending on the
/// studio crate directly.
pub use tsbe_studio::studio_session::Session;
