//! Horizontal velocity generators. SI units; delay is measured in time, not frames.
use super::super::MAX_LINEAR_SPEED_M_S;
use serde::Serialize;

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Choice {
    pub id: u8,
}

impl Choice {
    pub fn speed_limit(self) -> f64 {
        if self.id == 0 { MAX_LINEAR_SPEED_M_S } else { 0.060 }
    }
}

pub(super) fn norm(v: [f64; 2]) -> f64 { v[0].hypot(v[1]) }
fn limit(v: [f64; 2], speed: f64) -> [f64; 2] {
    let factor = (speed / norm(v)).min(1.);
    v.map(|a| a * factor)
}

// At dt >= 0.5 ms the 300 ms delay uses at most 601 entries.
const N: usize = 640;
const LAG: f64 = 0.30;
#[derive(Default,Clone,Copy)]
struct Sample {
    v: [f64; 2],
    dt: f64,
}
pub(super) struct Feel {
    v: [f64; 2],
    error: [f64; 2],
    spring_driven: bool,
    drift: f64,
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
            drift: 0.,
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
        self.drift = 0.;
        self.len = 0;
        self.duration = 0.;
        self.pending = 0.;
        self.preview = [0.; 2];
    }

    pub fn quiet(&self) -> bool {
        norm(self.v) < 0.00015 && norm(self.error) < 0.00004 &&
            self.pending < 1e-8
    }

    fn delayed(&mut self, vel: [f64; 2], dt: f64) -> [f64; 2] {
        self.fifo[(self.first + self.len) % N] = Sample { v: vel, dt };
        self.len += 1;
        self.duration += dt;
        if vel != [0.; 2] { self.pending += dt; }
        let mut out = [0.; 2];
        while self.duration > LAG + 1e-12 && self.len > 0 {
            let old = &mut self.fifo[self.first];
            let seconds = old.dt.min(self.duration - LAG);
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
        out
    }

    fn free_spring(&self) -> (f64, f64) {
        const FADE_SPEED: f64 = 0.0052; // m/s at the equilibrium point
        let (omega, damping) = (3.3, 0.10);
        // Twice the oscillator energy per unit mass. Include displacement so
        // damping does not spike at each turning point where velocity is zero.
        let energy = self.v[0].powi(2) + self.v[1].powi(2)
            + omega * omega * (self.error[0].powi(2) + self.error[1].powi(2));
        let relative = energy / FADE_SPEED.powi(2);
        (omega, damping + (0.90 - damping) / (1. + relative * relative))
    }

    pub fn tick(&mut self, mode: Choice, u: [f64; 2], command: [f64; 2], dt: f64) -> [f64; 2] {
        let speed = mode.speed_limit();
        let req = u.map(|v| v * speed);
        let zero = u == [0.; 2];
        match mode.id {
            1 => {
                let gain = 1. - (-dt / 0.5).exp();
                for (v, r) in self.v.iter_mut().zip(req) {
                    *v += gain * (r - *v);
                }
            }
            2 | 5 | 6 => {
                // Hand off at the last smoothed command in either direction.
                // A cleared spring (brake/lift) cannot restart on neutral input.
                let driven = !zero;
                if mode.id == 2 && driven != self.spring_driven {
                    self.spring_driven = driven;
                    self.error = [0.; 2];
                    self.v = limit(command, speed);
                }
                // Virtual target integrates LS. Bounded target lead limits catch-up after saturation.
                let (omega, zeta) = match mode.id {
                    2 if zero => self.free_spring(),
                    2 => (8., 0.3),
                    5 => (8., 2.),
                    _ => (8., 0.2),
                };
                // Heavy mode needs 2ζv/ω of lead to reach the full speed.
                let lead = if mode.id == 5 { 2. * zeta * speed / omega } else { 0.020 };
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
            _ => self.v = req,
        }
        self.v = limit(self.v, speed);
        if zero && self.quiet() { self.clear(); }
        self.v
    }
}
