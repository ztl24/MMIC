//! Horizontal velocity generators. SI units; delay is measured in time, not frames.
use super::super::STICK_DEADZONE;
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// Resultant XY command limit for all manual game modes, including standard.
pub(super) const HORIZONTAL_LIMIT_M_S: f64 = 0.100;

// Keep steering responsive while allowing the ice to coast on release.
const ICE_DRIVE_TAU_S: f64 = 0.50;
const ICE_COAST_TAU_S: f64 = 1.10;
const SPRING_RELEASE_DAMPING: f64 = 0.06;

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Choice {
    pub id: u8,
}

impl Choice {
    pub const COUNT: u8 = 6; // Standard plus five challenge modes.
}

pub(super) fn norm(v: [f64; 2]) -> f64 { v[0].hypot(v[1]) }
fn limit(v: [f64; 2], speed: f64) -> [f64; 2] {
    let factor = (speed / norm(v)).min(1.);
    v.map(|a| a * factor)
}

// At dt >= 0.5 ms, reserve two samples per ms plus the incoming sample.
const LAG_MS: (u16, u16) = (120, 300);
const GOOD_MS: (u16, u16) = (1500, 3500);
const LOSS_MS: (u16, u16) = (180, 420);
const N: usize = LAG_MS.1 as usize * 2 + 2;
#[derive(Default,Clone,Copy)]
struct Sample {
    v: [f64; 2],
    dt: f64,
}
pub(super) struct Feel {
    v: [f64; 2],
    error: [f64; 2],
    spring_driven: bool,
    spring_release_speed: f64,
    drift: f64,
    pub mud_progress: f64,
    mud_direction: [f64; 2],
    rng: u64,
    pub delay_ms: u16,
    good_left: f64,
    loss_left: f64,
    fifo: Box<[Sample]>,
    first: usize,
    len: usize,
    duration: f64,
    pending: f64,
    pub preview: [f64; 2],
}

impl Default for Feel {
    fn default() -> Self {
        Self {
            v: [0.; 2],
            error: [0.; 2],
            spring_driven: false,
            spring_release_speed: 0.,
            drift: 0.,
            mud_progress: 0.,
            mud_direction: [0.; 2],
            // Seed once before entering the control loop. Tests use a repeatable stream.
            rng: if cfg!(test) { 42 } else {
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
            },
            delay_ms: 0,
            good_left: 0.,
            loss_left: 0.,
            fifo: vec![Sample::default();N].into_boxed_slice(),
            first: 0,
            len: 0,
            duration: 0.,
            pending: 0.,
            preview: [0.; 2],
        }
    }
}

impl Feel {
    pub fn clear(&mut self) {
        self.v = [0.; 2];
        self.error = [0.; 2];
        self.spring_driven = false;
        self.spring_release_speed = 0.;
        self.drift = 0.;
        self.mud_progress = 0.;
        self.mud_direction = [0.; 2];
        self.good_left = 0.;
        self.loss_left = 0.;
        self.clear_queue();
    }

    fn clear_queue(&mut self) {
        self.delay_ms = 0;
        self.len = 0;
        self.duration = 0.;
        self.pending = 0.;
        self.preview = [0.; 2];
    }

    pub fn quiet(&self) -> bool {
        norm(self.v) < 0.00015 && norm(self.error) < 0.00004 &&
            self.pending < 1e-8
    }

    // Local pseudo-random timing only. No I/O or locks in the callback.
    fn draw_ms(&mut self, (min, max): (u16, u16)) -> u16 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        min + ((self.rng >> 32) % u64::from(max - min + 1)) as u16
    }

    pub fn dropping(&self) -> bool { self.loss_left > 1e-12 }

    fn delayed(&mut self, vel: [f64; 2], dt: f64) -> [f64; 2] {
        if self.dropping() {
            self.loss_left -= dt;
            if self.dropping() { return [0.; 2]; }
        }
        if vel != [0.; 2] {
            // Count actual input time across taps. A dropout cancels all unsent
            // motion and ignores both axes until a fresh segment can begin.
            if self.good_left <= 0. {
                self.good_left = f64::from(self.draw_ms(GOOD_MS)) * 0.001;
            }
            self.good_left -= dt;
            if self.good_left <= 1e-12 {
                self.good_left = 0.;
                self.loss_left = f64::from(self.draw_ms(LOSS_MS)) * 0.001;
                self.clear_queue();
                return [0.; 2];
            }
        } else if self.len == 0 {
            return [0.; 2];
        }
        // Only change latency at an empty queue. This preserves ordering and
        // prevents a shorter new delay from compressing pending commands.
        if self.len == 0 { self.delay_ms = self.draw_ms(LAG_MS); }
        let lag = f64::from(self.delay_ms) * 0.001;
        self.fifo[(self.first + self.len) % N] = Sample { v: vel, dt };
        self.len += 1;
        self.duration += dt;
        if vel != [0.; 2] { self.pending += dt; }
        let mut out = [0.; 2];
        while self.duration > lag + 1e-12 && self.len > 0 {
            let old = &mut self.fifo[self.first];
            let seconds = old.dt.min(self.duration - lag);
            for (i, o) in out.iter_mut().enumerate() {
                *o += old.v[i] * seconds / dt;
            }
            self.duration -= seconds;
            if old.v != [0.; 2] { self.pending -= seconds; }
            old.dt -= seconds;
            if old.dt <= 1e-12 {
                self.first = (self.first + 1) % N;
                self.len -= 1;
            }
        }
        for i in 0..2 { self.preview[i] += (vel[i] - out[i]) * dt; }
        if self.pending < 1e-8 { self.clear_queue(); }
        out
    }

    fn free_spring(&self) -> (f64, f64) {
        const FADE_SPEED: f64 = 0.0052; // m/s at the equilibrium point
        // Above the old 60 mm/s limit, give the jerk-limited output more time
        // to reverse. Keep the frequency fixed throughout this release.
        let fast = ((self.spring_release_speed - 0.060) / 0.040).clamp(0., 1.);
        let (omega, damping) = (3.3 - 0.8 * fast, SPRING_RELEASE_DAMPING);
        // Twice the oscillator energy per unit mass. Include displacement so
        // damping does not spike at each turning point where velocity is zero.
        let energy = self.v[0].powi(2) + self.v[1].powi(2)
            + omega * omega * (self.error[0].powi(2) + self.error[1].powi(2));
        let relative = energy / FADE_SPEED.powi(2);
        (omega, damping + (0.90 - damping) / (1. + relative * relative))
    }

    // Static breakaway and sliding friction. Use radial stick travel before LB,
    // so fine control reduces the speed without making breakaway impossible.
    fn mud(&mut self, stick: [f64; 2], speed: f64, dt: f64) -> [f64; 2] {
        const BREAKAWAY: f64 = 0.60;
        const RESTICK: f64 = 0.25;
        let radius = norm(stick).min(1.);
        let travel = STICK_DEADZONE + (1. - STICK_DEADZONE) * radius;
        let reverse = stick[0] * self.mud_direction[0] + stick[1] * self.mud_direction[1] < 0.;
        if reverse || travel <= RESTICK { self.mud_progress = 0.; }
        self.mud_direction = stick;
        if self.mud_progress < 1. {
            if travel < BREAKAWAY {
                self.mud_progress = 0.;
                return [0.; 2];
            }
            // Sustained pressure frees the tool. Releasing early stores no motion.
            let effort = (travel - BREAKAWAY) / (1. - BREAKAWAY);
            let seconds = 0.450 - 0.230 * effort;
            self.mud_progress += dt / seconds;
            if self.mud_progress < 1. - 1e-12 { return [0.; 2]; }
            self.mud_progress = 1.;
        }
        let sliding = speed * (travel - RESTICK) / (1. - RESTICK);
        stick.map(|s| s / radius * sliding)
    }

    pub fn tick(&mut self, mode: Choice, stick: [f64; 2], gain: f64, command: [f64; 2], dt: f64) -> [f64; 2] {
        let u = stick.map(|v| v * gain);
        let speed = HORIZONTAL_LIMIT_M_S;
        let req = u.map(|v| v * speed);
        let zero = u == [0.; 2];
        match mode.id {
            1 => {
                let tau = if zero { ICE_COAST_TAU_S } else { ICE_DRIVE_TAU_S };
                let gain = 1. - (-dt / tau).exp();
                for (v, r) in self.v.iter_mut().zip(req) {
                    *v += gain * (r - *v);
                }
            }
            2 => {
                // Hand off at the last smoothed command in either direction.
                // A cleared spring (brake/lift) cannot restart on neutral input.
                let driven = !zero;
                if driven != self.spring_driven {
                    self.spring_driven = driven;
                    self.error = [0.; 2];
                    self.v = limit(command, speed);
                    if zero { self.spring_release_speed = norm(self.v); }
                }
                // Virtual target integrates LS. Bounded target lead limits catch-up after saturation.
                let (omega, zeta) = if zero { self.free_spring() } else { (8., 0.3) };
                // A free spring can deflect up to v0/omega. Only driven motion
                // needs the 20 mm cap on virtual target lead.
                let lead = if zero { (self.spring_release_speed / omega).max(0.020) } else { 0.020 };
                for (i, r) in req.iter().enumerate() {
                    self.error[i] =
                        (self.error[i] + (r - self.v[i]) * dt).clamp(-lead, lead);
                    self.v[i] +=
                        dt * (omega * omega * self.error[i] - 2. * zeta * omega * self.v[i]);
                }
            }
            3 => {
                self.drift = if zero { self.drift + dt } else { 0. };
                for (v, a) in self.v.iter_mut().zip(u) {
                    *v += dt * 0.012 * a;
                }
                if self.drift >= 1.5 { self.v = [0.; 2]; }
            }
            4 => self.v = self.delayed(req, dt),
            5 => self.v = self.mud(stick, speed * gain, dt),
            _ => self.v = req,
        }
        self.v = limit(self.v, speed);
        // Natural gaps in mode 04 must not reset the intermittent signal.
        if mode.id != 4 && zero && self.quiet() { self.clear(); }
        self.v
    }
}
