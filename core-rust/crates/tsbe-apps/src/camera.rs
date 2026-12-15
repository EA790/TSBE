//! Ported from `apps/media/camera.ts`.
//!
//! The exposure and focus control loop, not the sensor: EV maths, a program-line
//! auto exposure, metering and a damped controller that settles.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exposure {
    pub iso: f64,
    pub shutter: f64,
    pub aperture: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraSpec {
    pub isos: &'static [f64],
    pub shutters: &'static [f64],
    pub apertures: &'static [f64],
    pub min_luma: f64,
    pub max_luma: f64,
}

pub const PHONE_SPEC: CameraSpec = CameraSpec {
    isos: &[25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0],
    shutters: &[
        1.0 / 8000.0,
        1.0 / 4000.0,
        1.0 / 2000.0,
        1.0 / 1000.0,
        1.0 / 500.0,
        1.0 / 250.0,
        1.0 / 125.0,
        1.0 / 60.0,
        1.0 / 30.0,
        1.0 / 15.0,
        1.0 / 8.0,
        1.0 / 4.0,
    ],
    apertures: &[1.8, 2.2, 2.8],
    min_luma: 0.001,
    max_luma: 1.0,
};

/// Exposure value at ISO 100 for a luminance reading, the photographic standard.
pub fn ev_from_luma(luma: f64) -> f64 {
    if luma <= 0.0 {
        return 20.0;
    }
    (luma.max(1e-6) / 0.125).log2()
}

pub fn ev_for(exposure: Exposure, luma: f64) -> f64 {
    ev_from_luma(luma) + (exposure.iso / 100.0).log2()
}

pub fn nearest(values: &[f64], target: f64) -> Result<f64, String> {
    let first = *values.first().ok_or("the ladder is empty")?;
    let mut best = first;
    let mut best_distance = (best - target).abs();
    for value in values {
        let distance = (value - target).abs();
        if distance < best_distance {
            best = *value;
            best_distance = distance;
        }
    }
    Ok(best)
}

/// Program-line auto exposure: the slowest shutter that keeps the lowest usable
/// ISO, then up the ISO ladder, then the slowest shutter at maximum ISO.
pub fn auto_expose(luma: f64, spec: CameraSpec) -> Exposure {
    let aperture = spec.apertures[0];
    let fastest = spec.shutters[0];
    let slowest = spec.shutters[spec.shutters.len() - 1];
    for iso in spec.isos {
        let ev = ev_from_luma(luma) + (iso / 100.0).log2();
        let ideal = 2f64.powf(-ev) * aperture * aperture;
        let shutter = nearest(spec.shutters, ideal).unwrap_or(fastest);
        if shutter <= fastest * 1.5 && ideal > fastest {
            return Exposure { iso: *iso, shutter, aperture };
        }
        if shutter >= slowest && ideal <= slowest {
            return Exposure { iso: *iso, shutter, aperture };
        }
    }
    let iso = *spec.isos.last().unwrap_or(&100.0);
    let ev = ev_from_luma(luma) + (iso / 100.0).log2();
    Exposure {
        iso,
        shutter: nearest(spec.shutters, 2f64.powf(-ev) * aperture * aperture).unwrap_or(fastest),
        aperture,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter {
    pub average: f64,
    pub clipped_highlights: f64,
    pub crushed_shadows: f64,
}

/// Meters an 8-bit greyscale frame.
pub fn meter_frame(grey: &[u8]) -> Meter {
    if grey.is_empty() {
        return Meter::default();
    }
    let mut sum = 0.0f64;
    let mut high = 0usize;
    let mut low = 0usize;
    for value in grey {
        sum += *value as f64;
        if *value >= 242 {
            high += 1;
        }
        if *value <= 5 {
            low += 1;
        }
    }
    let count = grey.len() as f64;
    Meter {
        average: sum / count / 255.0,
        clipped_highlights: high as f64 / count,
        crushed_shadows: low as f64 / count,
    }
}

#[derive(Clone, Debug)]
pub struct ExposureController {
    exposure: Exposure,
    spec: CameraSpec,
    damping: f64,
    settled: bool,
}

impl ExposureController {
    pub fn new(initial: Exposure, spec: CameraSpec, damping: f64) -> Result<Self, String> {
        if damping <= 0.0 || damping > 1.0 {
            return Err("damping must be in (0, 1]".to_string());
        }
        Ok(Self {
            exposure: initial,
            spec,
            damping,
            settled: false,
        })
    }

    pub fn current(&self) -> Exposure {
        self.exposure
    }

    pub fn has_settled(&self) -> bool {
        self.settled
    }

    /// One control step; blending happens in log space because exposure is multiplicative.
    pub fn step(&mut self, luma: f64) -> (Exposure, bool) {
        let target = auto_expose(luma, self.spec);
        let blend = |a: f64, b: f64| {
            (a.ln() * (1.0 - self.damping) + b.ln() * self.damping).exp()
        };
        let iso = nearest(self.spec.isos, blend(self.exposure.iso, target.iso))
            .unwrap_or(self.exposure.iso);
        let shutter = nearest(self.spec.shutters, blend(self.exposure.shutter, target.shutter))
            .unwrap_or(self.exposure.shutter);
        let changed = iso != self.exposure.iso || shutter != self.exposure.shutter;
        self.exposure = Exposure {
            iso,
            shutter,
            aperture: target.aperture,
        };
        self.settled = !changed;
        (self.exposure, changed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    pub x: f64,
    pub y: f64,
    pub locked: bool,
}

/// Selects a focus point; taps near the frame edge do not lock.
pub fn focus_at(x: f64, y: f64, width: f64, height: f64) -> Result<Focus, String> {
    if width <= 0.0 || height <= 0.0 {
        return Err("the frame must have a size".to_string());
    }
    let px = x.clamp(0.0, width);
    let py = y.clamp(0.0, height);
    let locked = px > width * 0.05 && px < width * 0.95 && py > height * 0.05 && py < height * 0.95;
    Ok(Focus { x: px, y: py, locked })
}

pub struct CameraApp;

impl crate::AppFeature for CameraApp {
    fn id(&self) -> u32 {
        24
    }
    fn key(&self) -> &'static str {
        "camera"
    }
    fn name(&self) -> &'static str {
        "Camera"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["evFromLuma", "autoExpose", "meterFrame", "ExposureController", "focusAt"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "device"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Exposure maths is real; the host reads the sensor and applies the settings."
    }
    fn run(&self, c: &mut Checks) {
        c.close("the reference luminance is 0 EV", ev_from_luma(0.125), 0.0, 1e-9);
        c.close("doubling luminance adds one EV", ev_from_luma(0.25), 1.0, 1e-9);
        c.close("halving luminance subtracts one EV", ev_from_luma(0.0625), -1.0, 1e-9);
        c.ok("darkness is clamped, not infinite", ev_from_luma(0.0) > 10.0);

        let daylight = auto_expose(0.5, PHONE_SPEC);
        c.ok(
            "the chosen shutter is a real step",
            PHONE_SPEC.shutters.contains(&daylight.shutter),
        );
        c.ok("the chosen ISO is a real step", PHONE_SPEC.isos.contains(&daylight.iso));
        c.close("the widest aperture is preferred", daylight.aperture, 1.8, 1e-9);

        let bright = auto_expose(0.9, PHONE_SPEC);
        let dim = auto_expose(0.02, PHONE_SPEC);
        c.ok("a bright scene uses a faster shutter", bright.shutter <= dim.shutter);
        c.ok("a dark scene raises ISO", dim.iso >= bright.iso);

        let base = Exposure { iso: 100.0, shutter: 1.0 / 60.0, aperture: 1.8 };
        c.close("ISO 100 at reference luma is 0 EV", ev_for(base, 0.125), 0.0, 1e-9);
        c.close(
            "doubling ISO adds one EV",
            ev_for(Exposure { iso: 200.0, ..base }, 0.125),
            1.0,
            1e-9,
        );

        let meter = meter_frame(&[128u8; 100]);
        c.close("the average is the mean luma", meter.average, 128.0 / 255.0, 1e-9);
        c.close("mid grey has no clipped highlights", meter.clipped_highlights, 0.0, 1e-9);
        let blown = meter_frame(&[255, 255, 0, 0]);
        c.close("half the frame is clipped", blown.clipped_highlights, 0.5, 1e-9);
        c.close("half the frame is crushed", blown.crushed_shadows, 0.5, 1e-9);
        c.close("an empty frame meters as zero", meter_frame(&[]).average, 0.0, 1e-9);

        let mut controller = ExposureController::new(base, PHONE_SPEC, 0.5).expect("valid damping");
        let (_, changed) = controller.step(0.02);
        c.ok("the first step changes exposure", changed);
        let mut steps = 1;
        while !controller.has_settled() && steps < 20 {
            controller.step(0.02);
            steps += 1;
        }
        c.ok("the controller settles", controller.has_settled());
        c.ok("and settles quickly", steps < 20);
        let settled = controller.current();
        c.ok("a dark scene ends at a high ISO", settled.iso >= 100.0);
        c.ok(
            "zero damping is rejected",
            ExposureController::new(settled, PHONE_SPEC, 0.0).is_err(),
        );
        c.ok(
            "over-unity damping is rejected",
            ExposureController::new(settled, PHONE_SPEC, 2.0).is_err(),
        );

        let focus = focus_at(500.0, 400.0, 1000.0, 800.0).expect("valid frame");
        c.close("the focus point is reported", focus.x, 500.0, 1e-9);
        c.ok("a centre tap locks", focus.locked);
        c.ok(
            "an edge tap does not lock",
            !focus_at(5.0, 400.0, 1000.0, 800.0).map(|f| f.locked).unwrap_or(true),
        );
        c.close(
            "a tap outside the frame is clamped",
            focus_at(-20.0, 900.0, 1000.0, 800.0).map(|f| f.y).unwrap_or(0.0),
            800.0,
            1e-9,
        );
        c.ok("a zero-size frame is rejected", focus_at(0.0, 0.0, 0.0, 0.0).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CameraApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
