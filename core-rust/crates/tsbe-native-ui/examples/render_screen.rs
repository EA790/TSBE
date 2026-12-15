//! Renders the native Studio screen to a PPM.
//!
//! Usage: `cargo run -p tsbe-native-ui --example render_screen -- out.ppm [w] [h]`
//! A windowed host would upload the same pixels to a GL texture; this keeps the
//! screen inspectable on a machine with no display.

use tsbe_native_ui::{NativeHost, Session};
use std::io::Write;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "native-screen.ppm".into());
    let width = args.next().and_then(|v| v.parse().ok()).unwrap_or(1280usize);
    let height = args.next().and_then(|v| v.parse().ok()).unwrap_or(800usize);

    let mut host = match NativeHost::open(Session::new_project("Native Screen"), width, height) {
        Ok(host) => host,
        Err(error) => {
            eprintln!("tsbe-native-ui: {error}");
            std::process::exit(1);
        }
    };
    if let Ok(frame) = host.frame(width, height) {
        println!(
            "{}×{} · {} triangles · {} fragments · {:.1} ms · {} colours",
            frame.width,
            frame.height,
            frame.stats.triangles,
            frame.stats.fragments,
            frame.duration_ms,
            frame.colour_count()
        );
    }

    let frame = host.last_frame();
    let file = match std::fs::File::create(&path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("cannot write {path}: {error}");
            std::process::exit(1);
        }
    };
    let mut writer = std::io::BufWriter::new(file);
    if let Err(error) = writeln!(writer, "P6\n{} {}\n255", frame.width, frame.height) {
        eprintln!("write failed: {error}");
        std::process::exit(1);
    }
    let mut rgb = Vec::with_capacity(frame.width * frame.height * 3);
    for pixel in frame.pixels.chunks_exact(4) {
        rgb.extend_from_slice(&pixel[0..3]);
    }
    if let Err(error) = writer.write_all(&rgb) {
        eprintln!("write failed: {error}");
        std::process::exit(1);
    }
}
