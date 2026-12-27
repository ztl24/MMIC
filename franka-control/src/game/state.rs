use super::{
    feel::{Choice, Feel, HORIZONTAL_LIMIT_M_S},
    home::HomeStage,
    *,
};
use serde::Serialize;
use Phase::*;

const MIN_DT: f64 = 0.0005;

// During a turn one axis can still accelerate while the other picks up speed.
// Reserve room for each axis to ramp its acceleration to zero at bounded jerk.
// Constrain the target before smoothing, never clip a smoothed command.
fn turn_target(v: &[f64; 6], a: &[f64; 6], mut xy: [f64; 2], limit: f64, dt: f64) -> [f64; 2] {
    let jerk = MAX_LINEAR_ACCEL_M_S2 * JERK_FACTOR;
    let reserve = [0, 1].map(|i| {
        let braking = a[i].signum() * (a[i].abs() - jerk * dt).max(0.);
        let next = v[i] + braking * dt;
        next.abs().max((next + braking * braking.abs() / (2. * jerk)).abs())
    });
    for i in 0..2 {
        let room = (limit * limit - reserve[1 - i].powi(2)).max(0.).sqrt();
        xy[i] = xy[i].clamp(-room, room);
    }
    xy
}

/// Slew one game velocity component. Keep the original approach curve, but
/// never overwrite the acceleration when the target crosses our trajectory.
fn smooth_axis(v: f64, a: f64, target: f64, max_a: f64, dt: f64) -> (f64, f64) {
    let jerk = max_a * JERK_FACTOR;
    let error = target - v;
    let needed = error / dt;
    let desired = if needed.abs() <= jerk * MIN_DT {
        // Even at the shortest next interval we can ramp this back to zero.
        needed
    } else {
        let approach = (2.0 * max_a * error.abs()).sqrt().min(max_a);
        // Reserve the velocity change needed to ramp acceleration down.
        // Solve |error| = b * dt + b² / (2 * jerk) for b >= 0.
        let braking = 2.0 * error.abs() / (dt + (dt * dt + 2.0 * error.abs() / jerk).sqrt());
        error.signum() * approach.min(braking)
    };
    let next_a = desired.clamp(a - jerk * dt, a + jerk * dt);
    // Land exactly only when the bounded acceleration actually permits it.
    let next_v = if next_a == needed { target } else { v + next_a * dt };
    (next_v, next_a)
}

#[derive(Default, Debug, PartialEq, Clone, Copy, Serialize)]
pub enum Phase {
    #[default]
    Aim,
    Homing,
    Closing,
    Opening,
    Stop,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Home,
    Close,
    Open,
}

// Count intentional corrections only. Spring rebound and other model motion
// must not be mistaken for a change in stick direction.
#[derive(Default, Clone, Copy, Serialize)]
pub struct AimStats {
    #[serde(skip)]
    last_direction: [f64; 2],
    #[serde(skip)]
    started: bool,
    pub seconds: f64,
    pub reversals: u32,
    pub brakes: u32,
}

impl AimStats {
    fn input(&mut self, v: [f64; 2]) {
        if v == [0.; 2] { return; }
        self.started = true;
        if v[0] * self.last_direction[0] + v[1] * self.last_direction[1] < 0. {
            self.reversals += 1;
        }
        self.last_direction = v;
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct DemoReset {
    pub generation: u32,
    pub held_ms: u16,
}

#[derive(Clone, Copy, Serialize)]
pub struct Frame {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub demo_reset: Option<DemoReset>,
    pub done: bool,
    pub stats: AimStats,
    pub phase: Phase,
    pub home_stage: HomeStage,
    pub mode: Choice,
    pub horizontal_limit_mm_s: f64,
    pub vertical_limit_mm_s: f64,
    pub preview: Option<Choice>,
    pub ready: bool,
    pub braking: bool,
    pub carrying: bool,
    pub grasp_unconfirmed: bool,
    pub base_mm: [f64; 3],
    pub hold: f64,
    pub deliveries: u32,
    pub reason: &'static str,
    pub pad: PadControls,
    pub pos: [f64; 3],
    pub angle: f64,
    pub queued: [f64; 2],
    pub delay_ms: u16,
    pub simulated_loss: bool,
    pub mud_progress: f64,
    pub requested: [f64; 2],
    pub target: [f64; 2],
    pub command: [f64; 6],
    pub measured: [f64; 3],
    pub elapsed: f64,
}

#[derive(Default)]
pub struct Game {
    stats: AimStats,
    mode: Choice,
    preview: Option<Choice>,
    phase: Phase,
    home_stage: HomeStage,
    feel: Feel,
    previous: PadControls,
    pub reason: &'static str,
    origin: Option<[f64; 3]>,
    pos: [f64; 3],
    last_pos: [f64; 3],
    last_angle: f64,
    angle: f64,
    measuring: f64,
    measured: [f64; 3],
    speed_angle: f64,
    v: [f64; 6],
    acc: [f64; 6],
    elapsed: f64,
    since: f64,
    still: f64,
    armed: bool,
    hold: Option<(Action, Duration)>,
    seq: u32,
    open_id: u32,
    carrying: bool,
    grasp_unconfirmed: bool,
    deliveries: u32,
}

impl Game {
    pub(super) fn hand_clear_for_restart(&self) -> bool {
        self.origin.is_some() && self.phase == Aim && self.hold.is_none()
            && !self.previous.b && !self.previous.y && !self.carrying && !self.grasp_unconfirmed
    }

    fn stopped(&self) -> bool {
        self.v == [0.; 6] && self.acc == [0.; 6]
    }

    fn brake(&mut self) {
        self.armed = false;
        self.hold = None;
        self.preview = None;
        self.feel.clear();
        self.still = 0.;
    }

    fn stop(&mut self, why: &'static str, g: &GripperShared) {
        if self.phase == Stop { return; }
        self.brake();
        self.phase = Stop;
        self.home_stage = HomeStage::Idle;
        self.reason = why;
        g.stop();
    }

    fn observe(&mut self, pose: Option<[f64; 16]>, dt: f64) -> bool {
        let Some(p) = pose.filter(|p| p.iter().all(|v| v.is_finite())) else {
            return false;
        };
        let xyz = [p[12], p[13], p[14]];
        self.angle = p[1].atan2(p[0]);
        if self.origin.is_none() {
            self.last_angle = self.angle;
        }
        let origin = *self.origin.get_or_insert(xyz);
        self.pos = std::array::from_fn(|i| xyz[i] - origin[i]);
        self.measuring += dt;
        if self.measuring >= 0.04 {
            self.measured =
                std::array::from_fn(|i|
                        (self.pos[i] - self.last_pos[i]) / self.measuring);
            let d = self.angle - self.last_angle;
            self.speed_angle = d.sin().atan2(d.cos()).abs() / self.measuring;
            self.measuring = 0.;
            self.last_pos = self.pos;
            self.last_angle = self.angle;
        }
        let quiet =
            self.feel.quiet() && self.stopped() &&
                    self.measured.iter().all(|v| v.abs() < 0.001) &&
                self.speed_angle < 0.015;
        self.still = if quiet { self.still + dt } else { 0. };
        true
    }

    fn selection(&mut self, p: PadControls, old: PadControls, neutral: bool)
        -> bool {
        let left = p.dpleft && !old.dpleft;
        let right = p.dpright && !old.dpright;
        if self.preview.is_none() &&
                (!neutral || self.still < 0.10 || left == right) {
            return false;
        }
        let mut choice = self.preview.unwrap_or(self.mode);
        if p.back && !old.back || p.start && !old.start {
            if self.preview.is_some() && !p.back && neutral {
                if self.mode != choice { self.stats = AimStats::default(); }
                self.mode = choice;
            }
            self.brake();
        } else {
            if left != right {
                let step = if left { Choice::COUNT - 1 } else { 1 };
                choice.id = (choice.id + step) % Choice::COUNT;
            }
            self.preview = Some(choice);
        }
        true
    }

    fn hold_action(&mut self, action: Action, period: Duration, g: &GripperShared) {
        let held = match self.hold {
            None => Duration::ZERO,
            Some((previous, elapsed)) if previous == action => elapsed.saturating_add(period),
            Some(_) => return self.brake(),
        };
        if held < LONG_PRESS {
            self.hold = Some((action, held));
            return;
        }
        self.hold = None;
        self.since = self.elapsed;
        self.feel.clear();
        match action {
            Action::Home => {
                self.phase = Homing;
                self.stats.last_direction = [0.; 2];
                self.select_home_leg();
            }
            Action::Close => {
                self.phase = Closing;
                self.seq = g.request_close();
            }
            Action::Open => {
                self.phase = Opening;
                self.open_id = g.request_open();
            }
        }
    }

    fn select_home_leg(&mut self) {
        self.home_stage = HomeStage::at_rest(self.pos);
        if self.home_stage == HomeStage::Arrived {
            self.end_home(HomeStage::Arrived);
        }
    }

    fn end_home(&mut self, result: HomeStage) {
        self.home_stage = result;
        self.phase = Aim;
        self.since = self.elapsed;
        self.brake();
    }

    // No allocation, I/O or hand protocol work in this path.
    pub fn tick(&mut self, p: PadControls, fresh: bool,
        pose: Option<[f64; 16]>, period: Duration, g: &GripperShared,
        quit: bool) -> Frame {
        let dt =
            if period.is_zero() {
                0.001
            } else { period.as_secs_f64().clamp(MIN_DT, 0.010) };
        self.elapsed += period.as_secs_f64();
        let old = std::mem::replace(&mut self.previous, p);
        if self.phase == Aim && self.stats.started {
            self.stats.seconds += period.as_secs_f64();
            if p.rb && !old.rb { self.stats.brakes += 1; }
        }
        let observed = self.observe(pose, dt);
        let status = g.status.load(Ordering::Acquire);
        if p.x || quit {
            self.stop("停止并退出", g);
        } else if !fresh {
            self.stop("手柄断开或输入过期", g);
        } else if !observed {
            self.stop("末端位姿无效", g);
        } else if status == GRIPPER_UNAVAILABLE {
            self.stop("夹爪连接失败，请检查终端", g);
        } else if status == GRIPPER_RUNTIME_ERROR {
            self.stop("夹爪指令或通信异常，请检查终端", g);
        } else if p.rb {
            match self.phase {
                Homing => self.end_home(HomeStage::Cancelled),
                Closing | Opening => self.stop("操作已中断，请检查夹爪", g),
                _ => self.brake(),
            }
        }

        let (x, y) = stick_radial(p.lx, p.ly);
        let lift = -stick_radial(0., p.ry).1;
        let gain = if p.lb { 0.3 } else { 1. };
        let stick = [-y, -x];
        let input = stick.map(|s| s * gain);
        let idle =
            lift == 0. && input == [0.; 2] && p.lt < TRIGGER_RELEASE_THRESHOLD &&
                p.rt < TRIGGER_RELEASE_THRESHOLD;
        let actions = p.a as u8 + p.b as u8 + p.y as u8;
        let menu =
            p.dpleft || p.dpright || p.dpup || p.dpdown || p.start || p.back;
        let released = idle && actions == 0 && !menu && !p.lb && !p.rb;
        let ready = self.still >= 0.10;
        if self.phase == Aim && (self.elapsed - self.since > 1.5 || (self.armed && !released)) {
            self.home_stage = HomeStage::Idle;
        }
        let base_mm = pose.filter(|_| observed).map_or([0.;3], |m| [m[12],m[13],m[14]].map(|v|v*1000.));
        let mut target = [0.; 6];
        if self.phase != Stop {
            if !self.armed {
                if released && ready && status == GRIPPER_READY {
                    self.armed = true;
                }
            } else if matches!(self.phase, Closing | Opening) {
                self.check_hand(g, p);
            } else if self.phase == Homing {
                if ready { self.select_home_leg(); }
                target[..3].copy_from_slice(&self.home_stage.target(self.pos));
            } else if actions > 1 || (self.hold.is_some() && actions == 0) {
                self.brake();
            } else if self.selection(p, old, idle && actions == 0 && !p.lb) {
                // Preselection never drives the arm.
            } else if actions == 1 {
                if !ready || !idle || menu || p.lb {
                    self.brake();
                } else {
                    let action = if p.a { Action::Home } else if p.b { Action::Close } else { Action::Open };
                    self.hold_action(action, period, g);
                }
            } else if lift != 0. {
                // Z has priority. Never replay a delayed XY command after lifting.
                self.feel.clear();
                target[2] = lift * gain * MAX_VERTICAL_SPEED_M_S;
            } else {
                self.stats.input(input);
                let outgoing = [self.v[0], self.v[1]];
                let xy = self.feel.tick(self.mode, stick, gain, outgoing, dt);
                target[..2].copy_from_slice(&xy);
                let lt = p.lt >= TRIGGER_RELEASE_THRESHOLD;
                let rt = p.rt >= TRIGGER_RELEASE_THRESHOLD;
                if lt != rt && let Some(m) = pose {
                    let omega = (p.rt - p.lt) * MAX_ANGULAR_SPEED_DEG_S.to_radians();
                    for j in 0..3 {
                        target[j + 3] = m[8 + j] * omega;
                    }
                }
            }
        }
        if target[0] != 0. || target[1] != 0. {
            let xy = turn_target(&self.v, &self.acc, [target[0], target[1]], HORIZONTAL_LIMIT_M_S, dt);
            target[..2].copy_from_slice(&xy);
        }
        for (i, t) in target.iter().enumerate() {
            let a =
                if i < 3 {
                    MAX_LINEAR_ACCEL_M_S2
                } else { MAX_ANGULAR_ACCEL_DEG_S2.to_radians() };
            (self.v[i], self.acc[i]) = smooth_axis(self.v[i], self.acc[i], *t, a, dt);
        }
        let done = self.phase == Stop && self.stopped();
        Frame {
            demo_reset: None,
            done,
            stats: self.stats,
            phase: self.phase,
            home_stage: self.home_stage,
            mode: self.mode,
            horizontal_limit_mm_s: HORIZONTAL_LIMIT_M_S * 1000.,
            vertical_limit_mm_s: MAX_VERTICAL_SPEED_M_S * 1000.,
            preview: self.preview,
            ready: self.phase == Aim && self.preview.is_none() && self.hold.is_none()
                && ready && self.armed && released,
            braking: !self.armed,
            carrying: self.carrying,
            grasp_unconfirmed: self.grasp_unconfirmed,
            base_mm,
            deliveries: self.deliveries,
            reason: self.reason,
            hold: self.hold.map_or(0., |(_, duration)| duration.as_secs_f64()),
            pad: p,
            pos: self.pos,
            angle: self.angle,
            queued: self.feel.preview,
            delay_ms: self.feel.delay_ms,
            simulated_loss: self.feel.dropping(),
            mud_progress: self.feel.mud_progress,
            requested: input,
            target: [target[0], target[1]],
            command: self.v,
            measured: self.measured,
            elapsed: self.elapsed,
        }
    }

    fn check_hand(&mut self, g: &GripperShared, p: PadControls) {
        let timeout = self.elapsed - self.since > CLOSING_TIMEOUT.as_secs_f64();
        if self.phase == Closing {
            if timeout {
                return self.stop("合爪超时", g);
            }
            if g.close_completed.load(Ordering::Acquire) != self.seq { return; }
            self.carrying = match g.close_result.load(Ordering::Relaxed) {
                GRIPPER_RESULT_OK => true,
                GRIPPER_RESULT_MISS => false,
                _ => return self.stop("合爪指令异常，请检查终端", g),
            };
            self.grasp_unconfirmed = !self.carrying;
        } else {
            if g.open_completed.load(Ordering::Acquire) == self.open_id {
                self.deliveries += 1;
                self.carrying = false;
                self.grasp_unconfirmed = false;
            } else if p.y && !p.b && !p.a {
                if timeout { self.stop("开爪超时", g); }
                return;
            }
            g.cancel_open();
        }
        self.phase = Aim;
        self.brake();
    }
}
