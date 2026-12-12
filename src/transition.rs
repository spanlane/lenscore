use crate::protocol::{BorderRadii, Rect};

/// Baseline 60Hz frame duration in milliseconds (`1000 / 60`).
pub const BASELINE_FRAME_DURATION_MS: f32 = 16.666_666;

/// Minimum clamped frame delta in milliseconds.
pub const MIN_FRAME_DELTA_MS: f32 = 1.0;

/// Maximum clamped frame delta in milliseconds (stall guard).
pub const MAX_FRAME_DELTA_MS: f32 = 64.0;

/// Default exponential lerp factor per baseline 60Hz frame.
pub const DEFAULT_LERP_FACTOR: f32 = 0.38;

/// Default per-channel convergence snap threshold in logical pixels.
pub const CONVERGENCE_THRESHOLD_PX: f32 = 0.5;

/// Default highlight outset padding in logical pixels.
pub const OUTSET_PADDING_PX: f32 = 4.0;

/// Configuration for [`AnimatedBounds`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct AnimatedBoundsConfig {
    pub baseline_lerp_factor: f32,
    pub convergence_threshold_px: f32,
    pub reduced_motion: bool,
}

impl Default for AnimatedBoundsConfig {
    fn default() -> Self {
        Self {
            baseline_lerp_factor: DEFAULT_LERP_FACTOR,
            convergence_threshold_px: CONVERGENCE_THRESHOLD_PX,
            reduced_motion: false,
        }
    }
}

/// Snapshot produced by [`AnimatedBounds::step`] and [`AnimatedBounds::state`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct StepOutcome {
    pub visible: bool,
    pub animating: bool,
    pub current: Rect,
    pub radii: BorderRadii,
}

/// Frame-rate-invariant animated highlight bounds and border-radii state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimatedBounds {
    config: AnimatedBoundsConfig,
    initialized: bool,
    visible: bool,
    animating: bool,
    current: Rect,
    target: Rect,
    current_radii: BorderRadii,
    target_radii: BorderRadii,
}

impl Default for AnimatedBounds {
    fn default() -> Self {
        Self::with_default_config()
    }
}

impl AnimatedBounds {
    /// Creates an uninitialized, hidden state machine with the given `config`.
    pub fn new(config: AnimatedBoundsConfig) -> Self {
        Self {
            config,
            initialized: false,
            visible: false,
            animating: false,
            current: Rect::default(),
            target: Rect::default(),
            current_radii: BorderRadii::ZERO,
            target_radii: BorderRadii::ZERO,
        }
    }

    /// Creates an uninitialized, hidden state machine with [`AnimatedBoundsConfig::default`].
    pub fn with_default_config() -> Self {
        Self::new(AnimatedBoundsConfig::default())
    }

    /// Returns the active configuration.
    pub const fn config(&self) -> AnimatedBoundsConfig {
        self.config
    }

    /// Enables or disables reduced-motion mode.
    ///
    /// When enabled while visible, snaps immediately to the active target and halts animation.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.config.reduced_motion = reduced;
        if reduced && self.visible && self.initialized {
            self.current = self.target;
            self.current_radii = self.target_radii;
            self.animating = false;
        }
    }

    /// Sets the target highlight rectangle and border radii.
    ///
    /// - If `!rect.is_valid()`, hides the overlay and resets `initialized = false`.
    /// - If not yet initialized or `reduced_motion` is enabled, snaps immediately to `rect`
    ///   with `visible = true` and `animating = false`.
    /// - Otherwise preserves `current` and begins (or retargets) smooth interpolation toward
    ///   `rect` and clamped `radii`.
    pub fn set_target(&mut self, rect: Rect, radii: BorderRadii) {
        if !rect.is_valid() {
            self.clear();
            return;
        }

        let clamped_radii = radii.clamped_for(rect);
        self.target = rect;
        self.target_radii = clamped_radii;

        if !self.initialized || self.config.reduced_motion {
            self.current = rect;
            self.current_radii = clamped_radii;
            self.initialized = true;
            self.visible = true;
            self.animating = false;
        } else {
            self.visible = true;
            if self.is_converged() {
                self.current = self.target;
                self.current_radii = self.target_radii;
                self.animating = false;
            } else {
                self.animating = true;
            }
        }
    }

    /// Hides the highlight and resets initialization state so the next valid target snaps.
    pub fn clear(&mut self) {
        self.initialized = false;
        self.visible = false;
        self.animating = false;
    }

    /// Advances the transition by `dt_ms` milliseconds and returns the resulting [`StepOutcome`].
    pub fn step(&mut self, dt_ms: f32) -> StepOutcome {
        if !self.visible || !self.initialized || !self.animating {
            return self.state();
        }

        if self.config.reduced_motion {
            self.current = self.target;
            self.current_radii = self.target_radii;
            self.animating = false;
            return self.state();
        }

        let alpha = frame_normalized_alpha(self.config.baseline_lerp_factor, dt_ms);

        self.current = Rect {
            x: lerp_f32(self.current.x, self.target.x, alpha),
            y: lerp_f32(self.current.y, self.target.y, alpha),
            width: lerp_f32(self.current.width, self.target.width, alpha),
            height: lerp_f32(self.current.height, self.target.height, alpha),
        };
        self.current_radii = BorderRadii {
            top_left: lerp_f32(self.current_radii.top_left, self.target_radii.top_left, alpha),
            top_right: lerp_f32(
                self.current_radii.top_right,
                self.target_radii.top_right,
                alpha,
            ),
            bottom_right: lerp_f32(
                self.current_radii.bottom_right,
                self.target_radii.bottom_right,
                alpha,
            ),
            bottom_left: lerp_f32(
                self.current_radii.bottom_left,
                self.target_radii.bottom_left,
                alpha,
            ),
        };

        if self.is_converged() {
            self.current = self.target;
            self.current_radii = self.target_radii;
            self.animating = false;
        }

        self.state()
    }

    /// Returns the current [`StepOutcome`] without advancing time.
    pub fn state(&self) -> StepOutcome {
        StepOutcome {
            visible: self.visible,
            animating: self.animating,
            current: self.current,
            radii: self.current_radii,
        }
    }

    fn is_converged(&self) -> bool {
        let threshold = if self.config.convergence_threshold_px.is_finite()
            && self.config.convergence_threshold_px > 0.0
        {
            self.config.convergence_threshold_px
        } else if self.config.convergence_threshold_px == 0.0 {
            0.0
        } else {
            CONVERGENCE_THRESHOLD_PX
        };

        let within = |a: f32, b: f32| -> bool {
            if threshold == 0.0 {
                a == b
            } else {
                abs_f32(a - b) < threshold
            }
        };

        within(self.current.x, self.target.x)
            && within(self.current.y, self.target.y)
            && within(self.current.width, self.target.width)
            && within(self.current.height, self.target.height)
            && within(self.current_radii.top_left, self.target_radii.top_left)
            && within(self.current_radii.top_right, self.target_radii.top_right)
            && within(
                self.current_radii.bottom_right,
                self.target_radii.bottom_right,
            )
            && within(
                self.current_radii.bottom_left,
                self.target_radii.bottom_left,
            )
    }
}

/// Computes the clamped, frame-rate-invariant interpolation factor `alpha` in `[0.0, 1.0]`.
///
/// Uses `alpha = 1 - (1 - k)^(dt / BASELINE_FRAME_DURATION_MS)` computed via pure `#![no_std]`
/// IEEE-754 `f64` `ln` and `exp`.
pub fn frame_normalized_alpha(baseline_lerp_factor: f32, dt_ms: f32) -> f32 {
    let factor = if baseline_lerp_factor.is_nan() {
        DEFAULT_LERP_FACTOR
    } else if baseline_lerp_factor <= 0.0 {
        return 0.0;
    } else if baseline_lerp_factor >= 1.0 {
        return 1.0;
    } else {
        baseline_lerp_factor
    };

    let clamped_dt = if dt_ms.is_nan() || dt_ms <= MIN_FRAME_DELTA_MS {
        MIN_FRAME_DELTA_MS
    } else if dt_ms >= MAX_FRAME_DELTA_MS {
        MAX_FRAME_DELTA_MS
    } else {
        dt_ms
    };

    let exponent = (clamped_dt as f64) / (BASELINE_FRAME_DURATION_MS as f64);
    let decay = exp_f64(exponent * ln_f64(1.0 - (factor as f64)));
    let alpha = (1.0 - decay) as f32;
    alpha.clamp(0.0, 1.0)
}

#[inline]
fn lerp_f32(current: f32, target: f32, alpha: f32) -> f32 {
    current + (target - current) * alpha
}

#[inline]
fn abs_f32(v: f32) -> f32 {
    if v < 0.0 { -v } else { v }
}

/// Pure `#![no_std]` natural logarithm `ln(x)` accurate to near full IEEE-754 `f64` precision.
pub fn ln_f64(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    if x == 1.0 {
        return 0.0;
    }

    let mut bits = x.to_bits();
    let biased_exp = (bits >> 52) & 0x7FF;
    let mut exp: i32;

    if biased_exp == 0 {
        // Subnormal input: scale by 2^54 to normalize.
        let scaled = x * 18_014_398_509_481_984.0_f64;
        bits = scaled.to_bits();
        exp = ((bits >> 52) & 0x7FF) as i32 - 1023 - 54;
    } else {
        exp = biased_exp as i32 - 1023;
    }

    let mut m = f64::from_bits((bits & 0x000F_FFFF_FFFF_FFFF) | (1023_u64 << 52));
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        exp += 1;
    }

    // m in [sqrt(2)/2, sqrt(2)] => |y| <= 3 - 2*sqrt(2) ~= 0.171573.
    let y = (m - 1.0) / (m + 1.0);
    let y2 = y * y;

    // ln(m) = 2 * y * (1 + y^2/3 + y^4/5 + ... + y^18/19), error < 3e-16.
    let mut poly = 1.0 / 19.0;
    poly = poly * y2 + 1.0 / 17.0;
    poly = poly * y2 + 1.0 / 15.0;
    poly = poly * y2 + 1.0 / 13.0;
    poly = poly * y2 + 1.0 / 11.0;
    poly = poly * y2 + 1.0 / 9.0;
    poly = poly * y2 + 1.0 / 7.0;
    poly = poly * y2 + 1.0 / 5.0;
    poly = poly * y2 + 1.0 / 3.0;
    poly = poly * y2 + 1.0;

    2.0 * y * poly + (exp as f64) * core::f64::consts::LN_2
}

/// Pure `#![no_std]` exponential `exp(x)` accurate to near full IEEE-754 `f64` precision.
pub fn exp_f64(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= -745.133_219_101_941_2 {
        return 0.0;
    }
    if x >= 709.782_712_893_384 {
        return f64::INFINITY;
    }

    // Range reduction: x = k * ln(2) + r, with |r| <= ln(2)/2 ~= 0.346574.
    let scaled = x * core::f64::consts::LOG2_E;
    let k = if scaled >= 0.0 {
        (scaled + 0.5) as i32
    } else {
        (scaled - 0.5) as i32
    };

    // Cody-Waite split of ln(2) for reduced cancellation error.
    const LN2_HI: f64 = 6.931_471_803_691_238_e-01;
    const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
    let kf = k as f64;
    let r = (x - kf * LN2_HI) - kf * LN2_LO;

    // 14th-order Taylor polynomial for exp(r), truncation error < 2e-18 on |r| <= 0.347.
    let mut poly = 1.0 / 87_178_291_200.0; // 1 / 14!
    poly = poly * r + 1.0 / 6_227_020_800.0; // 1 / 13!
    poly = poly * r + 1.0 / 479_001_600.0; // 1 / 12!
    poly = poly * r + 1.0 / 39_916_800.0; // 1 / 11!
    poly = poly * r + 1.0 / 3_628_800.0; // 1 / 10!
    poly = poly * r + 1.0 / 362_880.0; // 1 / 9!
    poly = poly * r + 1.0 / 40_320.0; // 1 / 8!
    poly = poly * r + 1.0 / 5_040.0; // 1 / 7!
    poly = poly * r + 1.0 / 720.0; // 1 / 6!
    poly = poly * r + 1.0 / 120.0; // 1 / 5!
    poly = poly * r + 1.0 / 24.0; // 1 / 4!
    poly = poly * r + 1.0 / 6.0; // 1 / 3!
    poly = poly * r + 1.0 / 2.0; // 1 / 2!
    poly = poly * r + 1.0; // 1 / 1!
    poly = poly * r + 1.0; // 1 / 0!

    if k >= -1022 {
        let scale = f64::from_bits(((k + 1023) as u64) << 52);
        poly * scale
    } else {
        let shift = k + 1022;
        let scale_hi = f64::from_bits(1_u64 << 52); // 2^(-1022)
        let scale_lo = f64::from_bits(((shift + 1023) as u64) << 52);
        (poly * scale_lo) * scale_hi
    }
}
