//! Starts the native Studio screen.
//!
//! Two modes, because CI has no display and a developer does:
//!   `tsbe-studio-native --frame out.ppm [width] [height]` paints one frame and
//!   exits, which is what the image tests and the docs use.
//!   `tsbe-studio-native` reads `editor_settings.json`, and opens the X11 window
//!   when the file asks for the native host.
//!
//! The settings decision is shared with the desktop shell through
//! `tsbe_native_ui::launch`, so both entry points behave identically.

use std::process::ExitCode;

use tsbe_native_ui::launch::{resolve, HostPlan};
use tsbe_native_ui::{NativeHost, Session};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut frame_path: Option<String> = None;
    let mut size = (1280usize, 800usize);
    let mut force_native = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--frame" => frame_path = args.next(),
            "--size" => {
                if let (Some(w), Some(h)) = (args.next(), args.next()) {
                    match (w.parse(), h.parse()) {
                        (Ok(w), Ok(h)) => size = (w, h),
                        _ => {
                            eprintln!("tsbe-studio-native: --size needs two positive integers");
                            return ExitCode::from(2);
                        }
                    }
                }
            }
            "--native" => force_native = true,
            "--help" | "-h" => {
                println!(
                    "tsbe-studio-native [--frame out.ppm] [--size W H] [--native]\n\
                     Without --frame, reads editor_settings.json and opens the native window\n\
                     when ui_host is \"native\" (or --native is passed)."
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("tsbe-studio-native: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }

    let (plan, reason) = if force_native {
        (HostPlan::Native, "forced on the command line".to_string())
    } else {
        resolve()
    };

    if let Some(path) = frame_path {
        let mut host = match NativeHost::open(Session::new_project("Native Screen"), size.0, size.1)
        {
            Ok(host) => host,
            Err(error) => {
                eprintln!("tsbe-studio-native: {error}");
                return ExitCode::FAILURE;
            }
        };
        let frame = match host.frame(size.0, size.1) {
            Ok(frame) => frame.clone(),
            Err(error) => {
                eprintln!("tsbe-studio-native: {error}");
                return ExitCode::FAILURE;
            }
        };
        println!(
            "{}×{} · {} triangles · {} fragments · {:.1} ms · {} colours",
            frame.width,
            frame.height,
            frame.stats.triangles,
            frame.stats.fragments,
            frame.duration_ms,
            frame.colour_count()
        );
        match write_ppm(&path, &frame.pixels, frame.width, frame.height) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("tsbe-studio-native: cannot write {path}: {error}");
                return ExitCode::FAILURE;
            }
        }
    }

    if plan != HostPlan::Native {
        println!("tsbe-studio-native: {reason}; the web view is the selected host");
        println!("Set ui_host to \"native\" in editor_settings.json, or pass --native.");
        return ExitCode::SUCCESS;
    }

    let host = match NativeHost::open(Session::new_project("Stories of Empires"), size.0, size.1) {
        Ok(host) => host,
        Err(error) => {
            eprintln!("tsbe-studio-native: {error}");
            return ExitCode::FAILURE;
        }
    };
    match tsbe_native_ui::window::run(host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tsbe-studio-native: {error}");
            ExitCode::FAILURE
        }
    }
}

fn write_ppm(path: &str, rgba: &[u8], width: usize, height: usize) -> std::io::Result<()> {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(out, "P6\n{width} {height}\n255")?;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for pixel in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&pixel[0..3]);
    }
    out.write_all(&rgb)
}
