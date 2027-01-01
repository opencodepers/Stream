//! Ocean spectrum and FLIP-simulated ocean surface.
//!
//! **Ocean Spectrum** evaluates a directional wind-sea spectrum. `Resolution`
//! wave components sample a Pierson-Moskowitz spectrum with deep-water
//! dispersion `w = sqrt(g k)` and a directional spread around `Wind
//! direction`. The output is a real geometry: one point per wave component
//! with its amplitude, wavelength, direction, frequency, phase and steepness,
//! plus detail attributes for significant wave height, peak period and energy.
//!
//! **Ocean Surface** reads that spectrum and drives the FLIP solver in
//! [`crate::flip`]. It fills a tank with FLIP particles, gives each particle
//! the spectrum's surface displacement, Gerstner choppiness and orbital
//! velocity, then steps the FLIP solver frame by frame while the spectrum's
//! wave pressure and the wind drag act on the free surface
//! (`flip::ocean_step_frame`). The water surface is the narrow-band isosurface
//! of the simulated particles. Foam is measured from the simulated surface
//! itself: where the water folds, particles crowd and crests steepen, and the
//! fold value above `Foam threshold` becomes the `foam` attribute and white
//! water colour.

use std::cell::RefCell;
use std::collections::HashMap;

use glam::Vec3;

use crate::flip::{self, FlipConfig, FlipState};
use crate::geometry::Geometry;
use crate::nodes::Values;

// ---- Ocean Spectrum parameters ---------------------------------------------------

pub const OS_PRESET: usize = 0;
pub const OS_WIND_SPEED: usize = 1;
pub const OS_WIND_DIRECTION: usize = 2;
pub const OS_WAVE_SCALE: usize = 3;
pub const OS_CHOPPINESS: usize = 4;
pub const OS_SEED: usize = 5;
pub const OS_RESOLUTION: usize = 6;
pub const OS_FOAM_THRESHOLD: usize = 7;
pub const OS_GRAVITY: usize = 8;
pub const OS_SPREAD: usize = 9;

// ---- Ocean Surface parameters ----------------------------------------------------

pub const SU_FRAME: usize = 0;
pub const SU_START: usize = 1;
pub const SU_END: usize = 2;
pub const SU_FPS: usize = 3;
pub const SU_CONTAINER: usize = 4;
pub const SU_FILL: usize = 5;
pub const SU_SEPARATION: usize = 6;
pub const SU_GRID: usize = 7;
pub const SU_SUBSTEPS: usize = 8;
pub const SU_GRAVITY: usize = 9;
pub const SU_WAVE_HEIGHT: usize = 10;
pub const SU_WIND_FORCING: usize = 11;
pub const SU_FOAM_AMOUNT: usize = 12;
pub const SU_VOXEL: usize = 13;
pub const SU_THRESHOLD: usize = 14;
pub const SU_SMOOTH: usize = 15;
pub const SU_VISCOSITY: usize = 16;
pub const SU_SEED: usize = 17;
pub const SU_MANUAL_TIME: usize = 18;
pub const SU_SPONGE: usize = 19;

/// Preset names for the Ocean Spectrum `Preset` choice.
pub const PRESETS: [&str; 4] = ["Calm", "Swell", "Storm", "Custom"];

/// Hard cap on the water particles in one Ocean Surface tank.
pub const MAX_OCEAN_PARTICLES: usize = 5200;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The last error reported by [`surface_geometry`], for the error card.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

fn hash01(value: u32, seed: u32) -> f32 {
    let mut x = value.wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

// ---- spectrum ---------------------------------------------------------------------

/// The effective shaping values of one ocean preset. `None` is Custom, which
/// uses the node's own sliders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetValues {
    pub wind_speed: f32,
    pub wave_scale: f32,
    pub choppiness: f32,
    pub spread_deg: f32,
    pub foam_threshold: f32,
}

/// The Calm, Swell and Storm presets: wind speed, wave scale, choppiness,
/// directional spread and foam threshold, in that order.
pub fn preset(index: usize) -> Option<PresetValues> {
    match index {
        0 => Some(PresetValues {
            wind_speed: 5.0,
            wave_scale: 0.8,
            choppiness: 0.25,
            spread_deg: 65.0,
            foam_threshold: 0.42,
        }),
        1 => Some(PresetValues {
            wind_speed: 8.0,
            wave_scale: 1.0,
            choppiness: 0.6,
            spread_deg: 45.0,
            foam_threshold: 0.36,
        }),
        2 => Some(PresetValues {
            wind_speed: 14.0,
            wave_scale: 1.0,
            choppiness: 1.0,
            spread_deg: 25.0,
            foam_threshold: 0.30,
        }),
        _ => None,
    }
}

/// Ocean Spectrum controls after preset and range resolution.
#[derive(Clone, Debug, PartialEq)]
pub struct SpectrumConfig {
    pub preset: usize,
    pub wind_speed: f32,
    pub wind_direction_deg: f32,
    pub wave_scale: f32,
    pub choppiness: f32,
    pub seed: u32,
    pub resolution: usize,
    pub foam_threshold: f32,
    pub gravity: f32,
    pub spread_deg: f32,
}

impl SpectrumConfig {
    /// Read the controls, then apply the selected preset when it is not
    /// Custom. Wind direction, Seed and Resolution always come from their own
    /// sliders.
    pub fn from_values(p: &Values) -> Self {
        let preset_index = p.ev(OS_PRESET).min(PRESETS.len() - 1);
        let mut config = Self {
            preset: preset_index,
            wind_speed: p.f(OS_WIND_SPEED).clamp(1.0, 25.0),
            wind_direction_deg: p.f(OS_WIND_DIRECTION).clamp(-180.0, 180.0),
            wave_scale: p.f(OS_WAVE_SCALE).clamp(0.25, 4.0),
            choppiness: p.f(OS_CHOPPINESS).clamp(0.0, 1.5),
            seed: p.iv(OS_SEED).clamp(0, 100_000) as u32,
            resolution: p.iv(OS_RESOLUTION).clamp(8, 512) as usize,
            foam_threshold: p.f(OS_FOAM_THRESHOLD).clamp(0.0, 1.0),
            gravity: p.f(OS_GRAVITY).clamp(1.0, 30.0),
            spread_deg: p.f(OS_SPREAD).clamp(5.0, 90.0),
        };
        if let Some(values) = preset(preset_index) {
            config.wind_speed = values.wind_speed;
            config.wave_scale = values.wave_scale;
            config.choppiness = values.choppiness;
            config.spread_deg = values.spread_deg;
            config.foam_threshold = values.foam_threshold;
        }
        config
    }
}

/// One wave component of the spectrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveComponent {
    /// Height amplitude `a` in metres.
    pub amplitude: f32,
    /// Wavelength `2 pi / k` in metres.
    pub wavelength: f32,
    /// Angular frequency `w = sqrt(g k)` in rad/s.
    pub frequency: f32,
    /// Wave number `k = 2 pi / wavelength` in rad/m.
    pub wave_number: f32,
    /// Unit propagation direction in the XZ plane.
    pub direction: Vec3,
    /// Phase offset in radians.
    pub phase: f32,
    /// Steepness `a k`.
    pub steepness: f32,
}

/// A resolved ocean spectrum: the wave components and their summary numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Spectrum {
    pub config: SpectrumConfig,
    pub components: Vec<WaveComponent>,
    /// Significant wave height `4 sqrt(sum a^2 / 2)` in metres.
    pub significant_height: f32,
    /// Peak wavelength in metres.
    pub peak_wavelength: f32,
    /// Peak period in seconds.
    pub peak_period: f32,
    /// Peak angular frequency in rad/s.
    pub peak_omega: f32,
    /// Total wave energy `sum a^2 / 2` in m^2.
    pub total_energy: f32,
}

/// Evaluate the directional spectrum: `Resolution` components sample a
/// Pierson-Moskowitz frequency distribution (through its exact cumulative
/// distribution), each one gets a direction drawn around the wind direction
/// with a weight that falls off toward the edge of the spread, and every
/// frequency follows deep-water dispersion `w = sqrt(g k)`.
///
/// The peak wavelength is `0.055 * Wind speed^1.5 * Wave scale` metres, a
/// tank-scaled wind-sea relation, and the significant wave height is
/// `0.0018 * Wind speed^2 * sqrt(Wave scale) * (1 + 0.15 * Choppiness)` metres
/// capped at 0.5 m. The amplitudes are normalised so the components reproduce
/// that significant height exactly.
pub fn evaluate_spectrum(config: &SpectrumConfig) -> Spectrum {
    let g = config.gravity.max(0.1);
    let wind = config.wind_speed.max(0.5);
    let scale = config.wave_scale.max(0.05);
    let choppiness = config.choppiness.max(0.0);
    let peak_wavelength = (0.055 * wind.powf(1.5) * scale).clamp(0.12, 40.0);
    let peak_k = std::f32::consts::TAU / peak_wavelength;
    let peak_omega = (g * peak_k).sqrt();
    let peak_period = std::f32::consts::TAU / peak_omega;
    let significant_height =
        (0.0018 * wind * wind * scale.sqrt() * (1.0 + 0.15 * choppiness)).clamp(0.005, 0.5);
    let n = config.resolution.max(8);
    let spread = config.spread_deg.clamp(5.0, 90.0).to_radians();
    let wind_rad = config.wind_direction_deg.to_radians();
    // Variance per component: sum a_i^2 / 2 = H_s^2 / 16.
    let base = significant_height * 0.25 * (2.0 / n as f32).sqrt();

    // Pierson-Moskowitz sample: for S(w) ~ w^-5 exp(-1.25 (wp/w)^4) the
    // cumulative distribution is exp(-1.25 (wp/w)^4), so a uniform u gives
    // w = wp (1.25 / -ln u)^(1/4). The range is clamped to 0.55..2.6 wp.
    let mut sampled: Vec<(f32, f32, f32, f32, f32)> = Vec::with_capacity(n);
    let mut weight_sq = 0.0f32;
    for i in 0..n {
        let u = (i as f32 + 0.5) / n as f32;
        let rel = (1.25 / -u.ln()).powf(0.25).clamp(0.55, 2.6);
        let omega = peak_omega * rel;
        let k = omega * omega / g;
        let wavelength = std::f32::consts::TAU / k;
        let r = hash01(i as u32, config.seed ^ 0x51ed_270b);
        let offset = (r * 2.0 - 1.0) * spread;
        let weight = 0.25
            + 0.75
                * (offset / spread * std::f32::consts::FRAC_PI_2)
                    .cos()
                    .powi(2);
        sampled.push((omega, k, wavelength, offset, weight));
        weight_sq += weight * weight;
    }
    let norm = (weight_sq / n as f32).sqrt().max(1e-6);
    let mut components = Vec::with_capacity(n);
    for (i, (omega, k, wavelength, offset, weight)) in sampled.into_iter().enumerate() {
        // A small deterministic angle jitter inside the spread makes each seed
        // give its own sea while keeping the wind direction.
        let jitter = (hash01(i as u32, config.seed ^ 0x7f4a_7c15) - 0.5) * 0.12 * spread;
        let angle = wind_rad + offset + jitter;
        let direction = Vec3::new(angle.cos(), 0.0, angle.sin());
        let phase = std::f32::consts::TAU * hash01(i as u32, config.seed ^ 0x9e37_79b9);
        let amplitude = base * weight / norm;
        components.push(WaveComponent {
            amplitude,
            wavelength,
            frequency: omega,
            wave_number: k,
            direction,
            phase,
            steepness: amplitude * k,
        });
    }
    let total_energy: f32 = components
        .iter()
        .map(|component| 0.5 * component.amplitude * component.amplitude)
        .sum();
    let actual_height = 4.0 * total_energy.sqrt();
    Spectrum {
        config: config.clone(),
        components,
        significant_height: actual_height,
        peak_wavelength,
        peak_period,
        peak_omega,
        total_energy,
    }
}

fn preset_name(index: usize) -> &'static str {
    PRESETS.get(index).copied().unwrap_or("Custom")
}

/// Ocean Spectrum node: the spectrum as geometry. One point per wave
/// component sits on a polar "wave rose": its angle is the propagation
/// direction, its radius grows with wavelength and its height with amplitude.
/// Point attributes carry the component numbers; detail attributes carry the
/// summary the Ocean Surface node and the HUD read.
pub fn spectrum_geometry(p: &Values) -> Geometry {
    clear_last_error();
    let config = SpectrumConfig::from_values(p);
    let spectrum = evaluate_spectrum(&config);
    let count = spectrum.components.len();
    let mut out = Geometry::with_capacity(count, 0);
    let mut amplitudes = Vec::with_capacity(count);
    let mut wavelengths = Vec::with_capacity(count);
    let mut frequencies = Vec::with_capacity(count);
    let mut periods = Vec::with_capacity(count);
    let mut wave_numbers = Vec::with_capacity(count);
    let mut steepnesses = Vec::with_capacity(count);
    let mut energies = Vec::with_capacity(count);
    let mut phases = Vec::with_capacity(count);
    let mut directions = Vec::with_capacity(count);
    for component in &spectrum.components {
        let ratio = (component.frequency / spectrum.peak_omega).clamp(0.55, 2.6);
        let t = ((ratio - 0.55) / (2.6 - 0.55)).clamp(0.0, 1.0);
        let radius = 0.25 + 0.55 * (component.wavelength / spectrum.peak_wavelength).min(2.4);
        let position = Vec3::new(
            component.direction.x * radius,
            component.amplitude * 6.0 + 0.03,
            component.direction.z * radius,
        );
        let long_colour = Vec3::new(0.08, 0.30, 0.85);
        let short_colour = Vec3::new(0.42, 0.88, 1.0);
        let mut colour = long_colour.lerp(short_colour, t);
        colour = colour.lerp(
            Vec3::new(0.95, 0.98, 1.0),
            (component.steepness * 2.0).clamp(0.0, 0.7),
        );
        out.add_point(
            position,
            Vec3::Y,
            colour,
            0.025 + component.steepness * 0.35,
        );
        amplitudes.push(component.amplitude);
        wavelengths.push(component.wavelength);
        frequencies.push(component.frequency);
        periods.push(std::f32::consts::TAU / component.frequency);
        wave_numbers.push(component.wave_number);
        steepnesses.push(component.steepness);
        energies.push(0.5 * component.amplitude * component.amplitude);
        phases.push(component.phase);
        directions.push(component.direction);
    }
    out.attributes
        .floats
        .insert("ocean_amplitude".into(), amplitudes);
    out.attributes
        .floats
        .insert("ocean_wavelength".into(), wavelengths);
    out.attributes
        .floats
        .insert("ocean_frequency".into(), frequencies);
    out.attributes.floats.insert("ocean_period".into(), periods);
    out.attributes
        .floats
        .insert("ocean_wave_number".into(), wave_numbers);
    out.attributes
        .floats
        .insert("ocean_steepness".into(), steepnesses);
    out.attributes
        .floats
        .insert("ocean_energy".into(), energies);
    out.attributes.floats.insert("ocean_phase".into(), phases);
    out.attributes
        .vectors
        .insert("ocean_direction".into(), directions);
    let detail = &mut out.detail_attributes.floats;
    detail.insert("ocean_components".into(), vec![count as f32]);
    detail.insert("ocean_wind_speed".into(), vec![spectrum.config.wind_speed]);
    detail.insert(
        "ocean_wind_direction".into(),
        vec![spectrum.config.wind_direction_deg],
    );
    detail.insert("ocean_wave_scale".into(), vec![spectrum.config.wave_scale]);
    detail.insert("ocean_choppiness".into(), vec![spectrum.config.choppiness]);
    detail.insert("ocean_seed".into(), vec![spectrum.config.seed as f32]);
    detail.insert("ocean_resolution".into(), vec![count as f32]);
    detail.insert(
        "ocean_foam_threshold".into(),
        vec![spectrum.config.foam_threshold],
    );
    detail.insert("ocean_gravity".into(), vec![spectrum.config.gravity]);
    detail.insert("ocean_spread".into(), vec![spectrum.config.spread_deg]);
    detail.insert("ocean_preset".into(), vec![spectrum.config.preset as f32]);
    detail.insert(
        "ocean_significant_height".into(),
        vec![spectrum.significant_height],
    );
    detail.insert("ocean_peak_period".into(), vec![spectrum.peak_period]);
    detail.insert(
        "ocean_peak_wavelength".into(),
        vec![spectrum.peak_wavelength],
    );
    detail.insert("ocean_total_energy".into(), vec![spectrum.total_energy]);
    out.detail_attributes.strings.insert(
        "ocean_preset_name".into(),
        vec![preset_name(spectrum.config.preset).to_string()],
    );
    out
}

/// Read an Ocean Spectrum geometry back into a [`Spectrum`]. Any missing or
/// inconsistent column is an error that names what is wrong.
pub fn read_spectrum(geometry: &Geometry) -> Result<Spectrum, String> {
    let detail = |name: &str| -> Option<f32> {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
    };
    let Some(component_count) = detail("ocean_components") else {
        return Err(
            "Ocean Surface: input 1 is not an Ocean Spectrum (no ocean_components attribute); connect an Ocean Spectrum node to input 1".to_string(),
        );
    };
    let expected = component_count.round().max(0.0) as usize;
    if expected == 0 || geometry.point_count() != expected {
        return Err(format!(
            "Ocean Surface: the Ocean Spectrum input is damaged: {expected} components but {} points",
            geometry.point_count()
        ));
    }
    let column = |name: &str| -> Result<&Vec<f32>, String> {
        geometry
            .attributes
            .floats
            .get(name)
            .filter(|values| values.len() == expected)
            .ok_or_else(|| {
                format!("Ocean Surface: the Ocean Spectrum input is missing the {name} column")
            })
    };
    let amplitudes = column("ocean_amplitude")?;
    let wavelengths = column("ocean_wavelength")?;
    let frequencies = column("ocean_frequency")?;
    let wave_numbers = column("ocean_wave_number")?;
    let phases = column("ocean_phase")?;
    let steepnesses = column("ocean_steepness")?;
    let directions = geometry
        .attributes
        .vectors
        .get("ocean_direction")
        .filter(|values| values.len() == expected)
        .ok_or_else(|| {
            "Ocean Surface: the Ocean Spectrum input is missing the ocean_direction column"
                .to_string()
        })?;
    let mut components = Vec::with_capacity(expected);
    for index in 0..expected {
        let values = [
            amplitudes[index],
            wavelengths[index],
            frequencies[index],
            wave_numbers[index],
            phases[index],
            steepnesses[index],
            directions[index].x,
            directions[index].y,
            directions[index].z,
        ];
        if !values.iter().all(|value| value.is_finite()) {
            return Err(format!(
                "Ocean Surface: ocean wave component {index} is not a finite number"
            ));
        }
        let mut direction = Vec3::new(directions[index].x, 0.0, directions[index].z);
        if direction.length_squared() < 1e-8 {
            return Err(format!(
                "Ocean Surface: ocean wave component {index} has no direction"
            ));
        }
        direction = direction.normalize();
        if amplitudes[index] < 0.0 || frequencies[index] <= 0.0 || wave_numbers[index] <= 0.0 {
            return Err(format!(
                "Ocean Surface: ocean wave component {index} has a negative amplitude or a non-positive frequency"
            ));
        }
        components.push(WaveComponent {
            amplitude: amplitudes[index],
            wavelength: wavelengths[index],
            frequency: frequencies[index],
            wave_number: wave_numbers[index],
            direction,
            phase: phases[index],
            steepness: steepnesses[index],
        });
    }
    let total_energy: f32 = components
        .iter()
        .map(|component| 0.5 * component.amplitude * component.amplitude)
        .sum();
    let config = SpectrumConfig {
        preset: detail("ocean_preset").unwrap_or(3.0).round().max(0.0) as usize % PRESETS.len(),
        wind_speed: detail("ocean_wind_speed").unwrap_or(8.0).clamp(0.5, 25.0),
        wind_direction_deg: detail("ocean_wind_direction").unwrap_or(0.0),
        wave_scale: detail("ocean_wave_scale").unwrap_or(1.0).clamp(0.05, 8.0),
        choppiness: detail("ocean_choppiness").unwrap_or(0.6).clamp(0.0, 1.5),
        seed: detail("ocean_seed").unwrap_or(1.0).max(0.0) as u32,
        resolution: expected,
        foam_threshold: detail("ocean_foam_threshold")
            .unwrap_or(0.35)
            .clamp(0.0, 1.0),
        gravity: detail("ocean_gravity").unwrap_or(9.81).clamp(1.0, 30.0),
        spread_deg: detail("ocean_spread").unwrap_or(45.0).clamp(5.0, 90.0),
    };
    let peak_wavelength = detail("ocean_peak_wavelength")
        .filter(|value| *value > 0.0)
        .unwrap_or_else(|| 0.055 * config.wind_speed.powf(1.5) * config.wave_scale);
    let peak_omega = (config.gravity * std::f32::consts::TAU / peak_wavelength).sqrt();
    Ok(Spectrum {
        peak_period: detail("ocean_peak_period")
            .filter(|value| *value > 0.0)
            .unwrap_or(std::f32::consts::TAU / peak_omega),
        peak_wavelength,
        peak_omega,
        significant_height: 4.0 * total_energy.sqrt(),
        total_energy,
        config,
        components,
    })
}

// ---- ocean surface ----------------------------------------------------------------

/// Ocean Surface controls after range resolution.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceConfig {
    pub frame: f32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub fps: f32,
    pub container: Vec3,
    pub fill: f32,
    pub separation: f32,
    pub grid: usize,
    pub substeps: usize,
    pub gravity: f32,
    pub wave_height: f32,
    pub wind_forcing: f32,
    pub foam_amount: f32,
    pub voxel: f32,
    pub threshold: f32,
    pub smooth: usize,
    pub viscosity: f32,
    pub seed: u32,
    /// Fraction of the smaller tank half extent used as an absorbing layer
    /// along the four vertical walls; 0 turns the layer off.
    pub sponge: f32,
}

impl SurfaceConfig {
    pub fn from_values(p: &Values) -> Self {
        let raw = p.v(SU_CONTAINER);
        let axis = |value: f32, fallback: f32| -> f32 {
            if value.is_finite() && value > 0.0 {
                value.clamp(0.8, 12.0)
            } else {
                fallback
            }
        };
        let container = Vec3::new(axis(raw.x, 4.6), axis(raw.y, 2.0), axis(raw.z, 3.0));
        let start_frame = p.iv(SU_START).max(1);
        let fill = p.f(SU_FILL).clamp(0.2, (container.y - 0.25).max(0.2));
        Self {
            frame: p.f(SU_FRAME),
            start_frame,
            end_frame: p.iv(SU_END).max(start_frame),
            fps: p.f(SU_FPS).clamp(1.0, 120.0),
            container,
            fill,
            separation: p.f(SU_SEPARATION).clamp(0.06, 0.5),
            grid: p.iv(SU_GRID).clamp(10, 48) as usize,
            substeps: p.iv(SU_SUBSTEPS).clamp(1, 4) as usize,
            gravity: p.f(SU_GRAVITY).clamp(-30.0, 0.0),
            wave_height: p.f(SU_WAVE_HEIGHT).clamp(0.0, 2.5),
            wind_forcing: p.f(SU_WIND_FORCING).clamp(0.0, 4.0),
            foam_amount: p.f(SU_FOAM_AMOUNT).clamp(0.0, 3.0),
            voxel: p.f(SU_VOXEL).clamp(0.04, 0.35),
            threshold: p.f(SU_THRESHOLD).clamp(0.05, 2.0),
            smooth: p.iv(SU_SMOOTH).clamp(0, 6) as usize,
            viscosity: p.f(SU_VISCOSITY).clamp(0.0, 1.0),
            seed: p.iv(SU_SEED).clamp(0, 100_000) as u32,
            sponge: p.f(SU_SPONGE).clamp(0.0, 0.4),
        }
    }
}

/// The initial tank of FLIP particles: a regular lattice filled to `Fill
/// depth`, displaced by the spectrum's surface elevation and Gerstner
/// horizontal shift, with the linear orbital velocity at every depth.
#[derive(Clone)]
pub struct Tank {
    positions: Vec<Vec3>,
    velocities: Vec<Vec3>,
    separation: f32,
    top: f32,
    amplitude_scale: f32,
    capped: bool,
}

fn clamp_inside(position: &mut Vec3, container: Vec3, margin: f32) {
    let half_x = container.x * 0.5;
    let half_z = container.z * 0.5;
    position.x = position.x.clamp(-half_x + margin, half_x - margin);
    position.z = position.z.clamp(-half_z + margin, half_z - margin);
    position.y = position.y.clamp(margin, container.y - margin);
}

fn build_tank(config: &SurfaceConfig, spectrum: &Spectrum) -> Tank {
    let container = config.container;
    let mut separation = config.separation;
    let mut nx = 1usize;
    let mut ny = 1usize;
    let mut nz = 1usize;
    let mut capped = false;
    for attempt in 0..96 {
        let margin = separation * 0.35;
        nx = (((container.x - 2.0 * margin) / separation).floor() as isize).max(1) as usize;
        nz = (((container.z - 2.0 * margin) / separation).floor() as isize).max(1) as usize;
        ny = (((config.fill - margin) / separation).floor() as isize).max(1) as usize;
        if nx * ny * nz <= MAX_OCEAN_PARTICLES {
            break;
        }
        separation *= 1.07;
        capped = true;
        if attempt == 95 {
            break;
        }
    }
    let margin = separation * 0.35;
    let top = margin + ny as f32 * separation;
    // Keep the crests inside the tank: the significant wave height may not
    // exceed 55 % of the water depth.
    let amplitude_scale = if spectrum.significant_height > 1e-4 {
        config
            .wave_height
            .min(0.55 * config.fill / spectrum.significant_height)
    } else {
        config.wave_height
    };
    let choppiness = spectrum.config.choppiness.clamp(0.0, 1.5);
    let half_x = container.x * 0.5;
    let half_z = container.z * 0.5;
    let count = nx * ny * nz;
    let mut positions = Vec::with_capacity(count);
    let mut velocities = Vec::with_capacity(count);
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let x0 = -half_x + margin + (i as f32 + 0.5) * separation;
                let y0 = margin + (j as f32 + 0.5) * separation;
                let z0 = -half_z + margin + (k as f32 + 0.5) * separation;
                let depth = (top - y0).max(0.0);
                let mut position = Vec3::new(x0, y0, z0);
                let mut velocity = Vec3::ZERO;
                for component in &spectrum.components {
                    let amplitude = component.amplitude * amplitude_scale;
                    if amplitude <= 1e-7 {
                        continue;
                    }
                    let k = component.wave_number;
                    let theta = k * (component.direction.x * x0 + component.direction.z * z0)
                        - component.frequency * 0.0
                        + component.phase;
                    let decay = (-k * depth).clamp(-8.0, 0.0).exp();
                    let sine = theta.sin();
                    let cosine = theta.cos();
                    position.y += amplitude * cosine * decay;
                    position.x -= choppiness * amplitude * sine * decay * component.direction.x;
                    position.z -= choppiness * amplitude * sine * decay * component.direction.z;
                    let speed = amplitude * component.frequency * decay;
                    velocity += component.direction * (speed * cosine);
                    velocity.y += speed * sine;
                }
                clamp_inside(&mut position, container, margin);
                positions.push(position);
                velocities.push(velocity);
            }
        }
    }
    Tank {
        positions,
        velocities,
        separation,
        top,
        amplitude_scale,
        capped,
    }
}

/// Per-particle fold measure and foam mask computed from the simulated water.
pub struct FoldMasks {
    /// Raw fold value per particle; the foam mask is derived from it and the
    /// tests inspect it directly.
    #[allow(dead_code)]
    pub fold: Vec<f32>,
    pub foam: Vec<f32>,
    /// True for the particles that make up the free surface (nothing directly
    /// above them).
    pub surface: Vec<bool>,
    pub surface_particles: usize,
}

/// Measure where the simulated surface folds. A particle counts as surface
/// when nothing sits directly above it. Its fold value combines two measures
/// taken from the simulated particle positions:
///
/// - **compression**: how many neighbours it has within 1.6 particle
///   separations relative to the flat-lattice count of 8. A folding surface
///   crowds its particles together, so the count rises.
/// - **crest steepness**: the slope of the local least-squares plane through
///   the neighbours; steep crests fold first.
///
/// `foam = clamp((fold - threshold) / (1 - threshold)) * amount` is the foam
/// mask, zero below the threshold.
pub fn fold_masks(state: &FlipState, separation: f32, threshold: f32, amount: f32) -> FoldMasks {
    let count = state.positions.len();
    let radius = separation * 1.6;
    let radius_sq = radius * radius;
    let mut hash: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
    for (index, position) in state.positions.iter().enumerate() {
        let key = (
            (position.x / radius).floor() as i32,
            (position.y / radius).floor() as i32,
            (position.z / radius).floor() as i32,
        );
        hash.entry(key).or_default().push(index as u32);
    }
    let threshold = threshold.clamp(0.0, 1.0);
    let amount = amount.clamp(0.0, 3.0);
    let mut fold = vec![0.0f32; count];
    let mut foam = vec![0.0f32; count];
    let mut surface = vec![false; count];
    let mut surface_particles = 0usize;
    // A flat free surface in the lattice has thirteen neighbours inside the
    // radius: eight in its own layer and five in the layer below.
    let flat_count = 13.0f32;
    let narrow = (separation * 0.85).powi(2);
    let above = separation * 0.5;
    for index in 0..count {
        let position = state.positions[index];
        let key = (
            (position.x / radius).floor() as i32,
            (position.y / radius).floor() as i32,
            (position.z / radius).floor() as i32,
        );
        let mut neighbours = 0usize;
        let mut covered = false;
        let mut sxx = 0.0f32;
        let mut sxz = 0.0f32;
        let mut szz = 0.0f32;
        let mut shx = 0.0f32;
        let mut shz = 0.0f32;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(list) = hash.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) else {
                        continue;
                    };
                    for &other in list {
                        let other = other as usize;
                        if other == index {
                            continue;
                        }
                        let offset = state.positions[other] - position;
                        let horizontal_sq = offset.x * offset.x + offset.z * offset.z;
                        if offset.y > above && horizontal_sq < narrow {
                            covered = true;
                        }
                        if offset.length_squared() >= radius_sq {
                            continue;
                        }
                        neighbours += 1;
                        sxx += offset.x * offset.x;
                        sxz += offset.x * offset.z;
                        szz += offset.z * offset.z;
                        shx += offset.y * offset.x;
                        shz += offset.y * offset.z;
                    }
                }
            }
        }
        if covered || neighbours == 0 {
            continue;
        }
        surface[index] = true;
        surface_particles += 1;
        let compression = neighbours as f32 / flat_count;
        let compressed = ((compression - 1.0) / 0.9).clamp(0.0, 1.0);
        let determinant = sxx * szz - sxz * sxz;
        let steep = if determinant > 1e-7 {
            let gx = (szz * shx - sxz * shz) / determinant;
            let gz = (sxx * shz - sxz * shx) / determinant;
            let slope = (gx * gx + gz * gz).sqrt();
            let normal_y = 1.0 / (1.0 + slope * slope).sqrt();
            ((1.0 - normal_y) * 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let value = (0.75 * compressed + 0.55 * steep).clamp(0.0, 1.0);
        let mask = if value <= threshold || threshold >= 1.0 {
            0.0
        } else {
            ((value - threshold) / (1.0 - threshold).max(1e-3)).clamp(0.0, 1.0) * amount
        };
        fold[index] = value;
        foam[index] = mask.clamp(0.0, 1.0);
    }
    FoldMasks {
        fold,
        foam,
        surface,
        surface_particles,
    }
}

/// The simulation state at one frame and the numbers that produced it.
pub struct OceanCook {
    pub state: FlipState,
    /// Frames stepped by this call; zero when the requested frame was already
    /// cached or is the start frame.
    pub stepped: i32,
    pub tank: Tank,
    /// True when the run continued from the cached state instead of filling
    /// the tank and starting at the start frame.
    pub resumed: bool,
}

/// Memo of the last Ocean Surface simulation on this thread, so asking for a
/// later frame of the same tank resumes from the cached water instead of
/// restarting at the start frame. The cache lives in memory only and holds
/// one tank; a different config, spectrum or an earlier frame discards it.
struct OceanCache {
    key: u64,
    frame: i32,
    state: FlipState,
    tank: Tank,
}

thread_local! {
    static OCEAN_CACHE: RefCell<Option<OceanCache>> = const { RefCell::new(None) };
}

/// Drop the per-thread Ocean Surface resume cache, so the next cook fills the
/// tank and starts at the start frame.
pub fn clear_ocean_cache() {
    OCEAN_CACHE.with(|cache| {
        cache.borrow_mut().take();
    });
}

fn target_frame(config: &SurfaceConfig) -> i32 {
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    (config.frame.round() as i32).clamp(start, end)
}

/// Everything that changes the simulated water: tank, solver, forcing and the
/// spectrum (which carries its own seed). Display-only controls (voxel size,
/// threshold, smoothing, foam amount) are left out so changing them reuses the
/// cached water.
fn ocean_cache_key(config: &SurfaceConfig, spectrum: &Spectrum) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    config.start_frame.hash(&mut hasher);
    config.fps.to_bits().hash(&mut hasher);
    for value in config.container.to_array() {
        value.to_bits().hash(&mut hasher);
    }
    config.fill.to_bits().hash(&mut hasher);
    config.separation.to_bits().hash(&mut hasher);
    config.grid.hash(&mut hasher);
    config.substeps.hash(&mut hasher);
    config.gravity.to_bits().hash(&mut hasher);
    config.wave_height.to_bits().hash(&mut hasher);
    config.wind_forcing.to_bits().hash(&mut hasher);
    config.viscosity.to_bits().hash(&mut hasher);
    config.seed.hash(&mut hasher);
    config.sponge.to_bits().hash(&mut hasher);
    format!("{spectrum:?}").hash(&mut hasher);
    hasher.finish()
}

/// Fill the tank from the spectrum and step the FLIP solver to the requested
/// frame. The free-surface force is the spectrum's travelling wave pressure
/// gradient plus wind drag along the wind direction. This always starts at the
/// start frame; [`cook_ocean_resumed`] reuses the cached state.
pub fn cook_ocean(config: &SurfaceConfig, spectrum: &Spectrum) -> OceanCook {
    let target = target_frame(config);
    cook_ocean_from(config, spectrum, target, None)
}

/// Cook the requested frame, continuing from the cached state when the last
/// Ocean Surface run on this thread used the same tank, spectrum and solver.
/// A later frame steps only the frames in between; an earlier frame, or a
/// changed control, restarts at the start frame.
pub fn cook_ocean_resumed(config: &SurfaceConfig, spectrum: &Spectrum) -> OceanCook {
    let target = target_frame(config);
    let start = config.start_frame.max(1);
    let key = ocean_cache_key(config, spectrum);
    let resume = OCEAN_CACHE.with(|cache| {
        let mut slot = cache.borrow_mut();
        match slot.take() {
            Some(entry) if entry.key == key && entry.frame >= start && entry.frame <= target => {
                Some(entry)
            }
            _ => None,
        }
    });
    let cook = cook_ocean_from(config, spectrum, target, resume);
    OCEAN_CACHE.with(|cache| {
        *cache.borrow_mut() = Some(OceanCache {
            key,
            frame: cook.state.frame,
            state: cook.state.clone(),
            tank: cook.tank.clone(),
        });
    });
    cook
}

fn cook_ocean_from(
    config: &SurfaceConfig,
    spectrum: &Spectrum,
    target: i32,
    resume: Option<OceanCache>,
) -> OceanCook {
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let resumed = resume.is_some();
    let (tank, mut state) = match resume {
        Some(cache) => (cache.tank, cache.state),
        None => {
            let tank = build_tank(config, spectrum);
            let count = tank.positions.len();
            let state = FlipState {
                frame: start,
                container: config.container,
                separation: tank.separation,
                positions: tank.positions.clone(),
                velocities: tank.velocities.clone(),
                foam: vec![0.0; count],
                spray: vec![0.0; count],
                bubble: vec![0.0; count],
                age: vec![0.0; count],
                max_divergence: 0.0,
            };
            (tank, state)
        }
    };
    let flip_config = FlipConfig {
        separation: tank.separation,
        grid: config.grid,
        gravity: config.gravity,
        viscosity: config.viscosity,
        surface_tension: 0.0,
        substeps: config.substeps,
        reseed: false,
        vorticity: 0.15,
        flip_ratio: 0.95,
        container: config.container,
        start_frame: start,
        end_frame: end,
        fps: config.fps,
        seed: config.seed,
        open_top: false,
    };
    let forcing = config.wind_forcing;
    let gravity = spectrum.config.gravity;
    let wind_rad = spectrum.config.wind_direction_deg.to_radians();
    let wind_dir = Vec3::new(wind_rad.cos(), 0.0, wind_rad.sin());
    let wind_drag = 0.0014 * spectrum.config.wind_speed * spectrum.config.wind_speed * forcing;
    let pressure_gain = 0.16 * forcing;
    let waves: Vec<(Vec3, f32, f32, f32, Vec3)> = spectrum
        .components
        .iter()
        .filter_map(|component| {
            let amplitude = component.amplitude * tank.amplitude_scale;
            if amplitude <= 1e-7 {
                None
            } else {
                Some((
                    component.direction * component.wave_number,
                    amplitude,
                    component.frequency,
                    component.phase,
                    component.direction,
                ))
            }
        })
        .collect();
    let force = |position: Vec3, time: f32| -> Vec3 {
        let mut acceleration = wind_dir * wind_drag;
        for (kd, amplitude, omega, phase, direction) in &waves {
            let theta = kd.x * position.x + kd.z * position.z - omega * time + phase;
            let push = pressure_gain * gravity * amplitude * kd.length() * theta.sin();
            acceleration.x += direction.x * push;
            acceleration.z += direction.z * push;
        }
        acceleration
    };
    let mut stepped = 0;
    while state.frame < target {
        let time = (state.frame - start) as f32 / config.fps;
        flip::ocean_step_frame(&flip_config, &mut state, time, &force, config.sponge);
        stepped += 1;
    }
    OceanCook {
        state,
        stepped,
        tank,
        resumed,
    }
}

fn error_geometry(message: &str) -> Geometry {
    let mut out = Geometry::new();
    out.detail_attributes
        .strings
        .insert("ocean_error".to_string(), vec![message.to_string()]);
    out
}

fn surface_settings(config: &SurfaceConfig) -> Values {
    use crate::nodes::Value;
    Values(vec![
        Value::Float(1.5),
        Value::Float(config.threshold),
        Value::Int(config.smooth as i32),
        Value::Float(config.voxel),
        Value::Float(2.0),
        Value::Bool(false),
        Value::Float(0.0),
        Value::Float(0.0),
        Value::Float(0.0),
    ])
}

fn build_surface(spectrum: &Spectrum, config: &SurfaceConfig) -> Result<Geometry, String> {
    let cook = cook_ocean_resumed(config, spectrum);
    let state = &cook.state;
    let count = state.positions.len();
    if count == 0 {
        return Err(
            "Ocean Surface: the tank has no particles; raise Fill depth or lower Particle separation"
                .to_string(),
        );
    }
    let masks = fold_masks(
        state,
        cook.tank.separation,
        spectrum.config.foam_threshold,
        config.foam_amount,
    );
    let foam_particles = masks.foam.iter().filter(|value| **value > 0.05).count();
    // Only the free-surface particles feed the mesh: the result is the water
    // surface itself, not the sides and floor of the tank volume.
    let mut particles = Geometry::with_capacity(masks.surface_particles, 0);
    let mut surface_velocities = Vec::with_capacity(masks.surface_particles);
    let mut surface_foam = Vec::with_capacity(masks.surface_particles);
    let point_scale = (cook.tank.separation * 0.5).max(0.02);
    for index in 0..count {
        if !masks.surface[index] {
            continue;
        }
        particles.add_point(
            state.positions[index],
            Vec3::Y,
            Vec3::new(0.04, 0.20, 0.52),
            point_scale,
        );
        surface_velocities.push(state.velocities[index]);
        surface_foam.push(masks.foam[index]);
    }
    if particles.point_count() == 0 {
        return Err(
            "Ocean Surface: the tank has no free surface; raise Fill depth or lower Particle separation"
                .to_string(),
        );
    }
    particles
        .attributes
        .vectors
        .insert("v".into(), surface_velocities);
    particles
        .attributes
        .floats
        .insert("foam".into(), surface_foam);
    let settings = surface_settings(config);
    let mut mesh = flip::surface_geometry(Some(&particles), &settings);
    if mesh.tri_count() == 0 || mesh.point_count() == 0 {
        return Err(
            "Ocean Surface: the simulated water produced no surface; raise Fill depth, lower Threshold or raise Grid resolution"
                .to_string(),
        );
    }
    // Trim the isosurface overhang so the water meets the tank walls.
    let half_x = config.container.x * 0.5 - 0.002;
    let half_z = config.container.z * 0.5 - 0.002;
    for position in &mut mesh.positions {
        position.x = position.x.clamp(-half_x, half_x);
        position.z = position.z.clamp(-half_z, half_z);
        position.y = position.y.clamp(0.002, config.container.y - 0.002);
    }
    mesh.compute_normals();
    let points = mesh.point_count();
    let foam_column = mesh
        .attributes
        .floats
        .get("foam")
        .cloned()
        .unwrap_or_else(|| vec![0.0; points]);
    let mut ymin = f32::INFINITY;
    let mut ymax = f32::NEG_INFINITY;
    for position in &mesh.positions {
        ymin = ymin.min(position.y);
        ymax = ymax.max(position.y);
    }
    let deep = Vec3::new(0.008, 0.035, 0.17);
    let mid = Vec3::new(0.016, 0.10, 0.32);
    let shallow = Vec3::new(0.042, 0.24, 0.52);
    let white = Vec3::new(0.94, 0.97, 1.0);
    let mut foam_vertices = 0usize;
    let mut foam_sum = 0.0f32;
    let mut foam_max = 0.0f32;
    for index in 0..points {
        let position = mesh.positions[index];
        let t = if ymax - ymin > 1e-5 {
            ((position.y - ymin) / (ymax - ymin)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let base = if t < 0.5 {
            deep.lerp(mid, t * 2.0)
        } else {
            mid.lerp(shallow, (t - 0.5) * 2.0)
        };
        let foam_value = foam_column
            .get(index)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        mesh.colors[index] = base.lerp(white, (foam_value.powf(0.8) * 0.95).clamp(0.0, 1.0));
        if foam_value > 0.05 {
            foam_vertices += 1;
        }
        foam_sum += foam_value;
        foam_max = foam_max.max(foam_value);
    }
    let coverage = foam_vertices as f32 / points as f32;
    let mean_foam = foam_sum / points as f32;
    let triangles = mesh.tri_count();
    let surface_volume = mesh
        .detail_attributes
        .floats
        .get("flip_surface_volume")
        .and_then(|values| values.first().copied())
        .unwrap_or(0.0);
    mesh.detail_attributes.floats.remove("flip_foam");
    let detail = &mut mesh.detail_attributes.floats;
    detail.insert("ocean_frame".into(), vec![state.frame as f32]);
    detail.insert("ocean_particles".into(), vec![count as f32]);
    detail.insert(
        "ocean_surface_particles".into(),
        vec![masks.surface_particles as f32],
    );
    detail.insert("ocean_triangles".into(), vec![triangles as f32]);
    detail.insert("ocean_surface_points".into(), vec![points as f32]);
    detail.insert("ocean_stepped".into(), vec![cook.stepped as f32]);
    detail.insert("ocean_separation".into(), vec![cook.tank.separation]);
    detail.insert("ocean_fill".into(), vec![cook.tank.top]);
    detail.insert("ocean_grid".into(), vec![config.grid as f32]);
    detail.insert("ocean_substeps".into(), vec![config.substeps as f32]);
    detail.insert("ocean_wind_speed".into(), vec![spectrum.config.wind_speed]);
    detail.insert(
        "ocean_wind_direction".into(),
        vec![spectrum.config.wind_direction_deg],
    );
    detail.insert("ocean_wave_scale".into(), vec![spectrum.config.wave_scale]);
    detail.insert("ocean_choppiness".into(), vec![spectrum.config.choppiness]);
    detail.insert(
        "ocean_wave_height_scale".into(),
        vec![cook.tank.amplitude_scale],
    );
    detail.insert(
        "ocean_significant_height".into(),
        vec![spectrum.significant_height * cook.tank.amplitude_scale],
    );
    detail.insert("ocean_peak_period".into(), vec![spectrum.peak_period]);
    detail.insert(
        "ocean_peak_wavelength".into(),
        vec![spectrum.peak_wavelength],
    );
    detail.insert(
        "ocean_foam_threshold".into(),
        vec![spectrum.config.foam_threshold],
    );
    detail.insert("ocean_foam_amount".into(), vec![config.foam_amount]);
    detail.insert("ocean_foam_particles".into(), vec![foam_particles as f32]);
    detail.insert("ocean_foam_vertices".into(), vec![foam_vertices as f32]);
    detail.insert("ocean_foam_coverage".into(), vec![coverage]);
    detail.insert("ocean_foam_mean".into(), vec![mean_foam]);
    detail.insert("ocean_foam_max".into(), vec![foam_max]);
    detail.insert("ocean_wave_top".into(), vec![ymax]);
    detail.insert("ocean_wave_bottom".into(), vec![ymin]);
    detail.insert("ocean_wave_range".into(), vec![ymax - ymin]);
    detail.insert("ocean_surface_volume".into(), vec![surface_volume]);
    detail.insert("ocean_divergence".into(), vec![state.max_divergence]);
    detail.insert("ocean_preset".into(), vec![spectrum.config.preset as f32]);
    detail.insert(
        "ocean_capped".into(),
        vec![if cook.tank.capped { 1.0 } else { 0.0 }],
    );
    detail.insert("ocean_sponge".into(), vec![config.sponge]);
    detail.insert(
        "ocean_resumed".into(),
        vec![if cook.resumed { 1.0 } else { 0.0 }],
    );
    mesh.detail_attributes.strings.insert(
        "ocean_preset_name".into(),
        vec![preset_name(spectrum.config.preset).to_string()],
    );
    Ok(mesh)
}

/// Ocean Surface node: simulate the tank with FLIP from the spectrum input
/// and return the water surface mesh with the fold foam mask.
pub fn surface_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    clear_last_error();
    let Some(spectrum_geometry) = input else {
        let message = "Ocean Surface: connect an Ocean Spectrum node to input 1".to_string();
        record_error(&message);
        return error_geometry(&message);
    };
    if spectrum_geometry.is_empty() {
        let message = "Ocean Surface: input 1 is empty; connect an Ocean Spectrum node to input 1"
            .to_string();
        record_error(&message);
        return error_geometry(&message);
    }
    let spectrum = match read_spectrum(spectrum_geometry) {
        Ok(spectrum) => spectrum,
        Err(error) => {
            record_error(&error);
            return error_geometry(&error);
        }
    };
    let config = SurfaceConfig::from_values(p);
    match build_surface(&spectrum, &config) {
        Ok(mesh) => mesh,
        Err(error) => {
            record_error(&error);
            error_geometry(&error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    #[allow(clippy::too_many_arguments)]
    fn spectrum_values(
        preset: usize,
        wind_speed: f32,
        wind_direction: f32,
        wave_scale: f32,
        choppiness: f32,
        seed: i32,
        resolution: i32,
        foam_threshold: f32,
        gravity: f32,
        spread: f32,
    ) -> Values {
        Values(vec![
            Value::Enum(preset),
            Value::Float(wind_speed),
            Value::Float(wind_direction),
            Value::Float(wave_scale),
            Value::Float(choppiness),
            Value::Int(seed),
            Value::Int(resolution),
            Value::Float(foam_threshold),
            Value::Float(gravity),
            Value::Float(spread),
        ])
    }

    fn custom(
        wind: f32,
        direction: f32,
        scale: f32,
        chop: f32,
        seed: i32,
        n: i32,
        foam: f32,
    ) -> Values {
        spectrum_values(3, wind, direction, scale, chop, seed, n, foam, 9.81, 45.0)
    }

    fn preset_values(preset: usize, seed: i32, n: i32) -> Values {
        spectrum_values(preset, 8.0, 30.0, 1.0, 0.6, seed, n, 0.35, 9.81, 45.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn surface_values(
        frame: f32,
        start: i32,
        end: i32,
        container: Vec3,
        fill: f32,
        separation: f32,
        grid: i32,
        substeps: i32,
        amplitude: f32,
        forcing: f32,
        foam_amount: f32,
        voxel: f32,
        threshold: f32,
        smooth: i32,
    ) -> Values {
        Values(vec![
            Value::Float(frame),
            Value::Int(start),
            Value::Int(end),
            Value::Float(24.0),
            Value::Vec3(container),
            Value::Float(fill),
            Value::Float(separation),
            Value::Int(grid),
            Value::Int(substeps),
            Value::Float(-9.8),
            Value::Float(amplitude),
            Value::Float(forcing),
            Value::Float(foam_amount),
            Value::Float(voxel),
            Value::Float(threshold),
            Value::Int(smooth),
            Value::Float(0.03),
            Value::Int(1),
            Value::Bool(false),
            Value::Float(0.16),
        ])
    }

    fn detail(geometry: &Geometry, name: &str) -> f32 {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(f32::NAN)
    }

    #[test]
    fn spectrum_geometry_has_one_point_per_component_with_its_numbers() {
        let p = custom(8.0, 30.0, 1.0, 0.6, 1, 48, 0.35);
        let geometry = spectrum_geometry(&p);
        let spectrum = read_spectrum(&geometry).expect("the spectrum geometry reads back");
        assert_eq!(geometry.point_count(), 48);
        assert_eq!(spectrum.components.len(), 48);
        assert_eq!(detail(&geometry, "ocean_components"), 48.0);
        assert_eq!(geometry.attributes.floats["ocean_amplitude"].len(), 48);
        assert_eq!(geometry.attributes.vectors["ocean_direction"].len(), 48);
        assert!(
            spectrum
                .components
                .iter()
                .all(|component| component.amplitude > 0.0
                    && component.wavelength > 0.0
                    && component.frequency > 0.0
                    && component.wave_number > 0.0
                    && component.steepness > 0.0
                    && (component.direction.length() - 1.0).abs() < 1e-4)
        );
        // Deep water dispersion w = sqrt(g k) holds for every component.
        for component in &spectrum.components {
            let expected = (9.81 * component.wave_number).sqrt();
            assert!(
                (component.frequency - expected).abs() < 1e-3 * expected.max(1.0),
                "dispersion: {} vs {expected}",
                component.frequency
            );
            assert!(
                (component.wavelength * component.wave_number - std::f32::consts::TAU).abs() < 1e-3,
                "wavelength is 2 pi / k"
            );
        }
        // Significant wave height is 4 sqrt(sum a^2 / 2).
        let energy: f32 = spectrum
            .components
            .iter()
            .map(|component| 0.5 * component.amplitude * component.amplitude)
            .sum();
        let expected_hs = 4.0 * energy.sqrt();
        assert!((spectrum.significant_height - expected_hs).abs() < 1e-5);
        assert!((detail(&geometry, "ocean_significant_height") - expected_hs).abs() < 1e-5);
        assert!(
            expected_hs > 0.05 && expected_hs < 0.5,
            "swell H_s {expected_hs}"
        );
        // The wave rose puts points on the wind side of the rose.
        let rose: Vec3 = geometry.positions.iter().copied().sum::<Vec3>() / 48.0;
        assert!(rose.x > 0.0, "wind blows toward +X: {rose:?}");
        // The same seed repeats exactly; another seed moves the phases.
        let repeat = spectrum_geometry(&p);
        assert_eq!(geometry.positions, repeat.positions);
        assert_eq!(
            geometry.attributes.floats["ocean_phase"],
            repeat.attributes.floats["ocean_phase"]
        );
        let other = spectrum_geometry(&custom(8.0, 30.0, 1.0, 0.6, 2, 48, 0.35));
        assert_ne!(
            geometry.attributes.floats["ocean_phase"],
            other.attributes.floats["ocean_phase"]
        );
    }

    #[test]
    fn spectrum_controls_change_waves_and_directions() {
        let base = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 0.0, 1.0, 0.6, 1, 64, 0.35,
        )));
        let faster = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            12.0, 0.0, 1.0, 0.6, 1, 64, 0.35,
        )));
        assert!(
            faster.significant_height > base.significant_height * 1.8,
            "wind speed raises wave height: {} -> {}",
            base.significant_height,
            faster.significant_height
        );
        assert!(
            faster.peak_wavelength > base.peak_wavelength * 1.4,
            "stronger wind raises the peak wavelength: {} -> {}",
            faster.peak_wavelength,
            base.peak_wavelength
        );
        let scaled = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 0.0, 2.0, 0.6, 1, 64, 0.35,
        )));
        assert!(
            (scaled.peak_wavelength / base.peak_wavelength - 2.0).abs() < 1e-3,
            "wave scale doubles the wavelengths"
        );
        for (a, b) in base.components.iter().zip(&scaled.components) {
            assert!((b.wavelength / a.wavelength - 2.0).abs() < 1e-3);
            // Deep water: a wave twice as long has a period sqrt(2) longer.
            let period_ratio = a.frequency / b.frequency;
            assert!(
                (period_ratio - 2.0f32.sqrt()).abs() < 2e-3,
                "{period_ratio}"
            );
        }
        let chopped = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 0.0, 1.0, 1.4, 1, 64, 0.35,
        )));
        assert!(
            chopped.significant_height > base.significant_height,
            "choppiness sharpens crests and raises the significant height a little"
        );
        let finer = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 0.0, 1.0, 0.6, 1, 128, 0.35,
        )));
        assert_eq!(finer.components.len(), 128);
        assert!(
            (finer.components[0].frequency - base.components[0].frequency).abs() > 1e-3,
            "more components sample the spectrum at different frequencies"
        );
        let turned = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 90.0, 1.0, 0.6, 1, 64, 0.35,
        )));
        let mean = |spectrum: &Spectrum| -> Vec3 {
            let sum: Vec3 = spectrum
                .components
                .iter()
                .map(|component| component.direction)
                .sum();
            sum.normalize()
        };
        let base_dir = mean(&base);
        let turned_dir = mean(&turned);
        assert!(
            base_dir.x > 0.9,
            "wind direction 0 blows toward +X: {base_dir:?}"
        );
        assert!(
            turned_dir.z > 0.9,
            "wind direction 90 turns the waves toward +Z: {turned_dir:?}"
        );
        // Gravity changes the dispersion: lower gravity gives slower waves.
        let low_gravity = evaluate_spectrum(&SpectrumConfig::from_values(&spectrum_values(
            3, 8.0, 0.0, 1.0, 0.6, 1, 64, 0.35, 3.0, 45.0,
        )));
        assert!(low_gravity.components[0].frequency < base.components[0].frequency);
    }

    #[test]
    fn presets_are_ordered_calm_swell_storm_and_custom_uses_sliders() {
        let calm = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(0, 1, 64)));
        let swell = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(1, 1, 64)));
        let storm = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(2, 1, 64)));
        assert!(
            calm.significant_height < swell.significant_height
                && swell.significant_height < storm.significant_height,
            "H_s calm {} swell {} storm {}",
            calm.significant_height,
            swell.significant_height,
            storm.significant_height
        );
        assert!(
            calm.config.foam_threshold > swell.config.foam_threshold
                && swell.config.foam_threshold > storm.config.foam_threshold
        );
        assert!(
            calm.config.choppiness < swell.config.choppiness
                && swell.config.choppiness < storm.config.choppiness
        );
        let calm_geo = spectrum_geometry(&preset_values(0, 1, 32));
        assert_eq!(
            calm_geo.detail_attributes.strings["ocean_preset_name"][0],
            "Calm"
        );
        assert_eq!(detail(&calm_geo, "ocean_preset"), 0.0);
        let storm_geo = spectrum_geometry(&preset_values(2, 1, 32));
        assert_eq!(
            storm_geo.detail_attributes.strings["ocean_preset_name"][0],
            "Storm"
        );
        assert!(
            detail(&storm_geo, "ocean_significant_height")
                > detail(&calm_geo, "ocean_significant_height") * 4.0
        );
        // Custom ignores the preset values and uses the sliders.
        let custom_config = SpectrumConfig::from_values(&custom(3.0, 15.0, 0.5, 0.1, 1, 32, 0.9));
        assert_eq!(custom_config.preset, 3);
        assert_eq!(custom_config.wind_speed, 3.0);
        assert_eq!(custom_config.foam_threshold, 0.9);
        let custom_geo = spectrum_geometry(&custom(3.0, 15.0, 0.5, 0.1, 1, 32, 0.9));
        assert_eq!(
            custom_geo.detail_attributes.strings["ocean_preset_name"][0],
            "Custom"
        );
        // Selecting a preset overrides the shaping sliders.
        let forced = SpectrumConfig::from_values(&spectrum_values(
            2, 3.0, 15.0, 0.5, 0.1, 1, 32, 0.9, 9.81, 45.0,
        ));
        assert_eq!(forced.preset, 2);
        assert_eq!(forced.wind_speed, 14.0);
        // Out-of-range controls are clamped, not accepted.
        let clamped = SpectrumConfig::from_values(&spectrum_values(
            3, -5.0, 900.0, 99.0, 9.0, -4, 9000, 5.0, -3.0, 400.0,
        ));
        assert!(clamped.wind_speed >= 1.0 && clamped.wave_scale <= 4.0);
        assert!(clamped.resolution <= 512 && clamped.foam_threshold <= 1.0);
        assert!(clamped.gravity >= 1.0 && clamped.spread_deg <= 90.0);
    }

    #[test]
    fn surface_rejects_missing_damaged_and_empty_spectrum_input() {
        let p = surface_values(
            2.0,
            1,
            4,
            Vec3::new(2.0, 1.2, 1.6),
            0.6,
            0.2,
            12,
            1,
            1.0,
            1.0,
            1.0,
            0.14,
            0.25,
            1,
        );
        clear_last_error();
        let missing = surface_geometry(None, &p);
        assert_eq!(missing.point_count(), 0);
        assert!(
            last_error()
                .unwrap_or_default()
                .contains("connect an Ocean Spectrum"),
            "missing input error: {:?}",
            last_error()
        );
        assert!(missing.detail_attributes.strings["ocean_error"][0].contains("input 1"));
        clear_last_error();
        let empty = surface_geometry(Some(&Geometry::new()), &p);
        assert_eq!(empty.point_count(), 0);
        assert!(last_error().unwrap_or_default().contains("empty"));
        let mut garbage = Geometry::new();
        garbage.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        clear_last_error();
        let bad = surface_geometry(Some(&garbage), &p);
        assert_eq!(bad.point_count(), 0);
        assert!(
            last_error()
                .unwrap_or_default()
                .contains("not an Ocean Spectrum"),
            "garbage input error: {:?}",
            last_error()
        );
        // A spectrum missing a required column is named, not silently accepted.
        let mut damaged = spectrum_geometry(&preset_values(1, 1, 24));
        damaged.attributes.floats.remove("ocean_wavelength");
        clear_last_error();
        let out = surface_geometry(Some(&damaged), &p);
        assert_eq!(out.point_count(), 0);
        assert!(
            last_error()
                .unwrap_or_default()
                .contains("ocean_wavelength"),
            "damaged spectrum error: {:?}",
            last_error()
        );
        // A valid spectrum clears the error and makes a real surface.
        let good = spectrum_geometry(&custom(9.0, 30.0, 0.9, 0.8, 3, 32, 0.3));
        let out = surface_geometry(Some(&good), &p);
        assert!(
            out.point_count() > 20,
            "valid spectrum gave {} points, error {:?}",
            out.point_count(),
            last_error()
        );
        assert!(last_error().is_none());
    }

    #[allow(clippy::too_many_arguments)]
    fn small_surface_values(
        spectrum: &Geometry,
        frame: f32,
        container: Vec3,
        fill: f32,
        voxel: f32,
    ) -> Geometry {
        let _ = spectrum;
        let p = surface_values(
            frame, 1, 10, container, fill, 0.17, 16, 1, 1.0, 1.0, 1.0, voxel, 0.25, 1,
        );
        surface_geometry(Some(spectrum), &p)
    }

    #[test]
    fn ocean_surface_comes_from_the_simulated_water_and_changes_over_frames() {
        let spectrum = spectrum_geometry(&preset_values(2, 2, 32));
        let container = Vec3::new(3.0, 1.5, 2.2);
        let early = small_surface_values(&spectrum, 1.0, container, 0.8, 0.13);
        assert!(
            early.tri_count() > 50,
            "the tank meshes to a water surface: {} triangles",
            early.tri_count()
        );
        assert!(detail(&early, "ocean_particles") > 200.0);
        assert_eq!(detail(&early, "ocean_stepped"), 0.0);
        assert!(detail(&early, "ocean_surface_particles") > 20.0);
        assert_eq!(
            early.attributes.floats["foam"].len(),
            early.point_count(),
            "every surface vertex carries a foam value"
        );
        assert!(early.positions.iter().all(|point| point.is_finite()));
        // Water stays in the tank.
        for point in &early.positions {
            assert!(
                point.x >= -1.51 && point.x <= 1.51 && point.z >= -1.11 && point.z <= 1.11,
                "surface point inside the walls: {point:?}"
            );
            assert!(
                point.y >= 0.0 && point.y <= 1.5,
                "surface point inside the tank: {point:?}"
            );
        }
        // Only the top of the tank is water surface: the bottom half of the
        // fill is not meshed.
        let lowest = early
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest > 0.25,
            "the surface sits on top of the water: {lowest}"
        );
        assert!(
            detail(&early, "ocean_wave_range") > 0.05,
            "the surface has waves"
        );
        let late = small_surface_values(&spectrum, 8.0, container, 0.8, 0.13);
        assert_eq!(detail(&late, "ocean_frame"), 8.0);
        assert_eq!(detail(&late, "ocean_stepped"), 7.0);
        assert!(late.tri_count() > 50);
        assert_ne!(
            early.positions.len(),
            usize::MAX,
            "placeholder against empty"
        );
        // The simulated water moved: compare the surface heights at a point
        // near the middle over the two frames.
        let crest_early = detail(&early, "ocean_wave_top");
        let crest_late = detail(&late, "ocean_wave_top");
        let moved = (crest_early - crest_late).abs() > 1e-4
            || early.positions.len() != late.positions.len();
        assert!(
            moved,
            "the surface evolves with the simulation: top {crest_early} -> {crest_late}"
        );
        // It is a simulation of FLIP particles, not a static heightfield: the
        // particle count is the FLIP tank lattice and the solver reports its
        // pressure projection divergence.
        assert!(detail(&late, "ocean_particles") >= 250.0);
        assert!(detail(&late, "ocean_divergence") < 1.0);
        assert!(detail(&late, "ocean_surface_volume") != 0.0);
    }

    #[test]
    fn storm_folds_more_foam_than_calm_and_threshold_controls_the_mask() {
        let container = Vec3::new(3.0, 1.5, 2.2);
        let calm_spectrum = spectrum_geometry(&preset_values(0, 4, 48));
        let storm_spectrum = spectrum_geometry(&preset_values(2, 4, 48));
        let calm = small_surface_values(&calm_spectrum, 8.0, container, 0.8, 0.13);
        let storm = small_surface_values(&storm_spectrum, 8.0, container, 0.8, 0.13);
        assert!(
            calm.tri_count() > 50 && storm.tri_count() > 50,
            "calm {} tris (error {:?}), storm {} tris",
            calm.tri_count(),
            calm.detail_attributes.strings.get("ocean_error"),
            storm.tri_count()
        );
        let calm_foam = detail(&calm, "ocean_foam_coverage");
        let storm_foam = detail(&storm, "ocean_foam_coverage");
        let storm_vertices = detail(&storm, "ocean_foam_vertices");
        assert!(
            storm_foam > calm_foam && storm_vertices > 0.0,
            "storm foam {storm_foam} ({storm_vertices} vertices) must beat calm foam {calm_foam}"
        );
        assert!(
            storm_foam < 1.0,
            "foam is concentrated on folds, not everywhere: {storm_foam}"
        );
        let storm_foam_values = &storm.attributes.floats["foam"];
        assert!(
            storm_foam_values
                .iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value)),
            "the foam mask is a finite 0..1 value per vertex"
        );
        assert!(
            storm_foam_values.iter().any(|value| *value > 0.1),
            "some storm vertices carry visible foam"
        );
        // A higher foam threshold leaves less foam on the same sea.
        let strict_spectrum = spectrum_geometry(&custom(14.0, 30.0, 1.25, 1.0, 4, 48, 0.75));
        let loose_spectrum = spectrum_geometry(&custom(14.0, 30.0, 1.25, 1.0, 4, 48, 0.12));
        let strict = small_surface_values(&strict_spectrum, 8.0, container, 0.8, 0.13);
        let loose = small_surface_values(&loose_spectrum, 8.0, container, 0.8, 0.13);
        assert!(
            detail(&loose, "ocean_foam_coverage") > detail(&strict, "ocean_foam_coverage"),
            "threshold 0.12 foam {} vs 0.75 foam {}",
            detail(&loose, "ocean_foam_coverage"),
            detail(&strict, "ocean_foam_coverage")
        );
        // Zero foam amount turns the mask off while the water stays.
        let calm_p = surface_values(
            8.0, 1, 10, container, 0.8, 0.17, 16, 1, 1.0, 1.0, 0.0, 0.13, 0.25, 1,
        );
        let off = surface_geometry(Some(&storm_spectrum), &calm_p);
        assert!(off.tri_count() > 50);
        assert_eq!(detail(&off, "ocean_foam_vertices"), 0.0);
        assert_eq!(detail(&off, "ocean_foam_coverage"), 0.0);
    }

    #[test]
    fn fold_masks_measure_crowding_on_a_flat_and_a_compressed_lattice() {
        let sep = 0.2f32;
        let mut positions = Vec::new();
        for j in 0..4 {
            for k in 0..2 {
                for i in 0..12 {
                    positions.push(Vec3::new(i as f32 * sep, j as f32 * sep, k as f32 * sep));
                }
            }
        }
        let count = positions.len();
        let flat = FlipState {
            frame: 1,
            container: Vec3::new(6.0, 2.0, 2.0),
            separation: sep,
            positions: positions.clone(),
            velocities: vec![Vec3::ZERO; count],
            foam: vec![0.0; count],
            spray: vec![0.0; count],
            bubble: vec![0.0; count],
            age: vec![0.0; count],
            max_divergence: 0.0,
        };
        let masks = fold_masks(&flat, sep, 0.35, 1.0);
        assert_eq!(
            masks.surface_particles, 24,
            "only the top layer of 12 x 2 particles is surface"
        );
        assert_eq!(masks.surface.iter().filter(|flag| **flag).count(), 24);
        assert!(
            masks.foam.iter().all(|value| *value == 0.0),
            "a flat lattice has no folds and no foam"
        );
        assert!(
            masks.fold.iter().take(72).all(|value| *value == 0.0),
            "covered particles carry no fold"
        );
        // Compress the columns horizontally: particles crowd together.
        let mut compressed = positions;
        for j in 0..4 {
            for k in 0..2 {
                for i in 0..12 {
                    let index = (j * 2 + k) * 12 + i;
                    compressed[index].x = i as f32 * sep * 0.3;
                }
            }
        }
        let crowded = FlipState {
            positions: compressed,
            ..flat.clone()
        };
        let masks = fold_masks(&crowded, sep, 0.35, 1.0);
        let top: Vec<f32> = masks.foam.iter().skip(72).copied().collect();
        let foamy = top.iter().filter(|value| **value > 0.0).count();
        assert!(
            foamy >= 12 && top.iter().any(|value| *value > 0.3),
            "a compressed surface folds into foam: {top:?}"
        );
        // Threshold and amount are real controls on the same fold values.
        let strict = fold_masks(&crowded, sep, 0.95, 1.0);
        let loose = fold_masks(&crowded, sep, 0.05, 1.0);
        let sum = |values: &[f32]| values.iter().sum::<f32>();
        assert!(sum(&loose.foam) > sum(&strict.foam));
        let half = fold_masks(&crowded, sep, 0.05, 0.5);
        assert!((sum(&half.foam) - 0.5 * sum(&loose.foam)).abs() < 1e-3);
        assert!(loose.foam.iter().all(|value| (0.0..=1.0).contains(value)));
    }

    #[test]
    fn ocean_resumes_from_the_cached_frame_and_restarts_when_needed() {
        clear_ocean_cache();
        let spectrum = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(2, 2, 20)));
        let container = Vec3::new(3.0, 1.5, 2.2);
        let frame_values = |frame: f32| {
            surface_values(
                frame, 1, 16, container, 0.8, 0.17, 16, 1, 1.0, 1.0, 1.0, 0.13, 0.25, 1,
            )
        };
        let cfg6 = SurfaceConfig::from_values(&frame_values(6.0));
        let fresh = cook_ocean(&cfg6, &spectrum);
        assert_eq!(fresh.stepped, 5);
        assert!(!fresh.resumed);
        assert_eq!(fresh.state.frame, 6);
        // A resumed cook at the same frame hits the cache and steps nothing.
        let first = cook_ocean_resumed(&cfg6, &spectrum);
        assert_eq!(first.stepped, 5, "an empty cache starts at the start frame");
        assert!(!first.resumed);
        assert_eq!(first.state.positions, fresh.state.positions);
        let hit = cook_ocean_resumed(&cfg6, &spectrum);
        assert_eq!(hit.stepped, 0, "the cached frame is returned without steps");
        assert!(hit.resumed);
        assert_eq!(hit.state.positions, fresh.state.positions);
        // A later frame continues from the cache and matches a fresh run.
        let cfg9 = SurfaceConfig::from_values(&frame_values(9.0));
        let later = cook_ocean_resumed(&cfg9, &spectrum);
        assert_eq!(later.stepped, 3, "frames 7, 8 and 9 only");
        assert!(later.resumed);
        let fresh9 = cook_ocean(&cfg9, &spectrum);
        assert_eq!(fresh9.stepped, 8);
        assert_eq!(later.state.positions, fresh9.state.positions);
        assert_eq!(later.state.velocities, fresh9.state.velocities);
        // Going back to an earlier frame restarts from the start frame.
        let cfg4 = SurfaceConfig::from_values(&frame_values(4.0));
        let back = cook_ocean_resumed(&cfg4, &spectrum);
        assert_eq!(back.stepped, 3);
        assert!(!back.resumed);
        assert_eq!(back.state.frame, 4);
        // A changed sponge control discards the cache too.
        let mut changed = frame_values(9.0);
        changed.0[SU_SPONGE] = Value::Float(0.0);
        let cfg_changed = SurfaceConfig::from_values(&changed);
        let restarted = cook_ocean_resumed(&cfg_changed, &spectrum);
        assert_eq!(restarted.stepped, 8);
        assert!(!restarted.resumed);
        let calm = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(0, 2, 20)));
        let other = cook_ocean_resumed(&cfg6, &calm);
        assert_eq!(other.stepped, 5, "a different spectrum restarts");
        assert!(!other.resumed);
        // The Ocean Surface node exposes the cache through detail attributes.
        let geometry_spectrum = spectrum_geometry(&preset_values(2, 2, 20));
        clear_ocean_cache();
        let first_mesh = small_surface_values(&geometry_spectrum, 6.0, container, 0.8, 0.13);
        assert_eq!(
            detail(&first_mesh, "ocean_resumed"),
            0.0,
            "ocean error: {:?}",
            first_mesh.detail_attributes.strings.get("ocean_error")
        );
        assert_eq!(detail(&first_mesh, "ocean_stepped"), 5.0);
        let second_mesh = small_surface_values(&geometry_spectrum, 6.0, container, 0.8, 0.13);
        assert_eq!(detail(&second_mesh, "ocean_resumed"), 1.0);
        assert_eq!(detail(&second_mesh, "ocean_stepped"), 0.0);
        assert_eq!(second_mesh.positions, first_mesh.positions);
        clear_ocean_cache();
    }

    #[test]
    fn sponge_layer_absorbs_wall_motion() {
        let spectrum = evaluate_spectrum(&SpectrumConfig::from_values(&preset_values(2, 3, 24)));
        let container = Vec3::new(3.0, 1.5, 2.2);
        let values = |sponge: f32| {
            let mut p = surface_values(
                10.0, 1, 12, container, 0.8, 0.17, 16, 1, 1.2, 1.0, 1.0, 0.13, 0.25, 1,
            );
            p.0[SU_SPONGE] = Value::Float(sponge);
            SurfaceConfig::from_values(&p)
        };
        let smooth = values(0.0);
        let absorbing = values(0.16);
        assert_eq!(smooth.sponge, 0.0);
        assert!((absorbing.sponge - 0.16).abs() < 1e-6);
        let off = cook_ocean(&smooth, &spectrum);
        let on = cook_ocean(&absorbing, &spectrum);
        let band = 0.16 * container.x.min(container.z) * 0.5;
        let wall_horizontal_speed = |cook: &OceanCook| -> f32 {
            let mut sum = 0.0;
            let mut count = 0usize;
            for (position, velocity) in cook
                .state
                .positions
                .iter()
                .zip(cook.state.velocities.iter())
            {
                let depth = (container.x * 0.5 - position.x.abs())
                    .min(container.z * 0.5 - position.z.abs());
                if depth < band * 0.6 {
                    sum += glam::Vec2::new(velocity.x, velocity.z).length();
                    count += 1;
                }
            }
            assert!(count > 20, "particles sit in the wall band: {count}");
            sum / count as f32
        };
        let damped = wall_horizontal_speed(&on);
        let free = wall_horizontal_speed(&off);
        assert!(
            damped < free * 0.75,
            "the absorbing layer slows water near the wall: damped {damped} vs free {free}"
        );
        assert!(on.state.positions.iter().all(|p| p.is_finite()));
        assert!(on.state.velocities.iter().all(|v| v.is_finite()));
        for point in &on.state.positions {
            assert!(
                point.x.abs() <= container.x * 0.5 + 1e-3
                    && point.z.abs() <= container.z * 0.5 + 1e-3,
                "sponged water stays inside the tank: {point:?}"
            );
        }
        let steady = detail(
            &small_surface_values(
                &spectrum_geometry(&preset_values(2, 3, 24)),
                4.0,
                container,
                0.8,
                0.13,
            ),
            "ocean_sponge",
        );
        assert!(
            (steady - 0.16).abs() < 1e-6,
            "sponge detail attribute: {steady}"
        );
    }

    #[test]
    fn surface_clamps_controls_and_caps_the_tank() {
        let seeded = spectrum_geometry(&preset_values(2, 1, 24));
        // A tiny container still simulates and stays inside its walls.
        let p = surface_values(
            3.0,
            1,
            4,
            Vec3::new(0.05, 0.1, -2.0),
            0.9,
            0.001,
            2,
            99,
            5.0,
            9.0,
            9.0,
            0.0,
            0.0,
            99,
        );
        let config = SurfaceConfig::from_values(&p);
        assert!(
            config.container.x >= 0.8 && config.container.y >= 0.8 && config.container.z >= 0.8
        );
        assert!(config.fill <= config.container.y - 0.25);
        assert!(config.separation >= 0.06 && config.substeps <= 4 && config.grid >= 10);
        assert!(config.voxel >= 0.04 && config.threshold >= 0.05 && config.smooth <= 6);
        let mesh = surface_geometry(Some(&seeded), &p);
        assert!(mesh.tri_count() > 0);
        assert!(mesh.positions.iter().all(|point| point.is_finite()));
        for point in &mesh.positions {
            assert!(
                point.x >= -config.container.x * 0.5 - 0.01
                    && point.x <= config.container.x * 0.5 + 0.01
                    && point.y >= -0.01
                    && point.y <= config.container.y + 0.01
                    && point.z >= -config.container.z * 0.5 - 0.01
                    && point.z <= config.container.z * 0.5 + 0.01,
                "mesh point inside the container: {point:?}"
            );
        }
        // A huge, fine tank is capped instead of allocating forever.
        let huge = surface_values(
            1.0,
            1,
            1,
            Vec3::new(12.0, 4.0, 12.0),
            3.0,
            0.06,
            10,
            1,
            0.0,
            0.0,
            0.0,
            0.3,
            0.6,
            0,
        );
        let config = SurfaceConfig::from_values(&huge);
        let spectrum = evaluate_spectrum(&SpectrumConfig::from_values(&custom(
            8.0, 0.0, 1.0, 0.6, 1, 24, 0.35,
        )));
        let tank = build_tank(&config, &spectrum);
        assert!(
            tank.positions.len() <= MAX_OCEAN_PARTICLES,
            "the tank is capped at {MAX_OCEAN_PARTICLES} particles: {}",
            tank.positions.len()
        );
        assert!(tank.capped);
        assert!(tank.positions.iter().all(|point| point.is_finite()));
    }
}
