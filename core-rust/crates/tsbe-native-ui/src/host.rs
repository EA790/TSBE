//! Host selection: the web shell or the native screen, with a real fallback.
//!
//! `UiHost` is stored in `editor_settings.json`; this module turns it into a
//! running host. A native start that cannot paint falls back to the web view
//! with a reason rather than showing a black window, and the reason is
//! returned to the caller so it reaches the log instead of being swallowed.

use tsbe_studio::settings::UiHost;

use crate::shell::{NativeFrame, NativeShell};
use crate::view::StudioView;
use tsbe_studio::studio_session::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// The native surface could not produce a frame.
    Paint(String),
    /// A frame came back blank, which means the layout or painter failed.
    Blank,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Paint(reason) => write!(f, "native UI paint failed: {reason}"),
            HostError::Blank => write!(f, "native UI produced a blank frame"),
        }
    }
}

impl std::error::Error for HostError {}

/// A running native host. Owns the shell and the frame most recently painted.
pub struct NativeHost {
    shell: NativeShell,
    last: NativeFrame,
    frames: u64,
}

impl NativeHost {
    /// Starts and paints one probe frame. Fails rather than opening a window
    /// that cannot draw.
    pub fn open(session: Session, width: usize, height: usize) -> Result<NativeHost, HostError> {
        if width < 240 || height < 180 {
            return Err(HostError::Paint(format!(
                "a {width}×{height} surface cannot show the editor (minimum 240×180)"
            )));
        }
        let mut shell = NativeShell::new(session);
        let last = shell.frame(width, height);
        validate(&last)?;
        Ok(NativeHost { shell, last, frames: 1 })
    }

    pub fn frame(&mut self, width: usize, height: usize) -> Result<&NativeFrame, HostError> {
        let frame = self.shell.frame(width, height);
        validate(&frame)?;
        self.last = frame;
        self.frames += 1;
        Ok(&self.last)
    }

    pub fn last_frame(&self) -> &NativeFrame {
        &self.last
    }

    /// The live view. Deliberately re-reads the session: the last painted frame
    /// predates any selection made since, and returning that would show the
    /// user a stale panel.
    pub fn view(&self) -> StudioView {
        StudioView::capture(&self.shell.session)
    }

    /// The view as it was when the last frame was painted.
    pub fn painted_view(&self) -> StudioView {
        self.last.view.clone()
    }

    pub fn select(&mut self, id: u32) -> bool {
        self.shell.select(id)
    }

    /// Read-only access to the shell, for status queries (last error, page).
    pub fn shell(&self) -> &NativeShell {
        &self.shell
    }

    pub fn shell_mut(&mut self) -> &mut NativeShell {
        &mut self.shell
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
}

fn validate(frame: &NativeFrame) -> Result<(), HostError> {
    if let Some(error) = &frame.error {
        return Err(HostError::Paint(error.clone()));
    }
    if frame.is_blank() || frame.colour_count() < 2 {
        return Err(HostError::Blank);
    }
    if frame.width < 2 || frame.height < 2 {
        return Err(HostError::Paint(format!(
            "surface is {}×{}",
            frame.width, frame.height
        )));
    }
    Ok(())
}

/// What the process should render with.
pub enum HostChoice {
    /// The React shell in a webview. The string says why.
    WebView(String),
    /// The native egui screen. Boxed because a running host carries the whole
    /// shell and last frame, which would otherwise size every `HostChoice`.
    Native(Box<NativeHost>),
}

impl HostChoice {
    pub fn is_native(&self) -> bool {
        matches!(self, HostChoice::Native(_))
    }

    /// Human-readable status for the settings panel.
    pub fn describe(&self) -> String {
        match self {
            HostChoice::WebView(reason) => format!("WebView · {reason}"),
            HostChoice::Native(host) => {
                format!("Native · egui · {}×{}", host.last.width, host.last.height)
            }
        }
    }
}

/// Opens the host the settings asked for. A native failure is not fatal: it
/// becomes a web view with a recorded reason, which is what the user needs to
/// see in the log before reporting a bug.
pub fn start_host(session: Session, requested: UiHost, width: usize, height: usize) -> HostChoice {
    match requested {
        UiHost::WebView => HostChoice::WebView("selected in settings".into()),
        UiHost::Native => match NativeHost::open(session, width, height) {
            Ok(host) => HostChoice::Native(Box::new(host)),
            Err(error) => HostChoice::WebView(format!("fell back: {error}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_host_paints_a_readable_frame() {
        let mut host = NativeHost::open(Session::new_project("Host"), 720, 480)
            .expect("native host starts on a plain CPU");
        let view = host.view();
        assert_eq!(view.title, "Host");
        assert_eq!(view.nodes.len(), 4);

        let first = host.last_frame().clone();
        assert_eq!(first.width, 720);
        assert_eq!(first.height, 480);
        assert!(first.colour_count() > 8, "colours: {}", first.colour_count());
        assert!(first.stats.triangles > 20, "triangles: {}", first.stats.triangles);
        assert!(first.stats.fragments > 2_000, "fragments: {}", first.stats.fragments);
        assert!(first.duration_ms >= 0.0);

        let rect = host.shell_mut().row_rect(2).expect("the cube row was drawn");
        assert!(rect.width() > 20.0 && rect.height() > 10.0);

        let second = host.frame(800, 600).expect("second frame");
        assert_eq!(second.width, 800);
        assert_eq!(host.frames(), 2);
    }

    #[test]
    fn painter_covers_the_surface_with_the_theme_background() {
        let host = NativeHost::open(Session::new_project("Pixels"), 320, 240).unwrap();
        let frame = host.last_frame();
        // The top-left corner is the rail/top bar, which is surface, not black.
        let corner = frame.pixel(0, 0);
        assert_eq!(&corner[0..3], &[0x14, 0x14, 0x16], "no unpainted pixels");
        assert_eq!(corner[3], 255);
    }

    #[test]
    fn webview_request_never_starts_the_native_shell() {
        let choice = start_host(Session::new_project("Web"), UiHost::WebView, 400, 300);
        match choice {
            HostChoice::WebView(reason) => assert!(reason.contains("selected")),
            HostChoice::Native(_) => panic!("a webview request must not open the native host"),
        }
        let native = start_host(Session::new_project("Native"), UiHost::Native, 400, 300);
        assert!(native.is_native());
        assert!(native.describe().starts_with("Native · egui"));
    }

    #[test]
    fn a_tiny_surface_is_refused_not_drawn_badly() {
        let error = NativeHost::open(Session::new_project("Tiny"), 1, 1).err();
        assert!(error.is_some(), "a 1×1 host cannot show an editor");
        let choice = start_host(Session::new_project("Tiny"), UiHost::Native, 1, 1);
        match choice {
            HostChoice::WebView(reason) => assert!(reason.contains("fell back"), "{reason}"),
            HostChoice::Native(_) => panic!("tiny native surface should fall back"),
        }
    }

    #[test]
    fn selection_round_trips_through_the_host() {
        let mut host = NativeHost::open(Session::new_project("Pick"), 640, 480).unwrap();
        assert!(host.select(1));
        assert_eq!(host.view().selected, Some(1));
        assert!(!host.select(9999), "unknown ids are refused");
        assert_eq!(host.view().selected, Some(1));
    }
}
