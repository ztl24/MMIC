//! Direct Xbox controller Cartesian jogging for a Franka Panda through FCI.
//!
//! Windows uses a dedicated XInput reader. The realtime callback only reads
//! published values. The SDL sidecar is retained for the comparison probes.

#[cfg(any(not(windows), feature = "fci-timing"))]
use std::io::{BufRead, BufReader};
#[cfg(any(not(windows), feature = "fci-timing"))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use franka_rust::FrankaEmika;
use robot_behavior::{Robot, RobotResult, behavior::*};
use serde::Deserialize;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct PadSnapshot {
    pub connected: bool,
    pub name: String,
    pub lx: f64,
    pub ly: f64,
    pub rx: f64,
    pub ry: f64,
    pub lt: f64,
    pub rt: f64,
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub y: bool,
    pub back: bool,
    pub start: bool,
    pub ls: bool,
    pub rs: bool,
    pub lb: bool,
    pub rb: bool,
    pub dpup: bool,
    pub dpdown: bool,
    pub dpleft: bool,
    pub dpright: bool,
    pub error: Option<String>,
}

/// Copy-only subset read by the realtime control callback.
#[derive(Clone, Copy, Debug, Default)]
struct PadControls {
    lx: f64,
    ly: f64,
    rx: f64,
    ry: f64,
    x: bool,
    a: bool,
    b: bool,
    y: bool,
    lt: f64,
    rt: f64,
}

struct XboxShared {
    snapshot: RwLock<PadSnapshot>,
    last_update_ms: AtomicU64,
    /// Lock-free realtime copy: four stick axes as i16 fixed point (LX, LY,
    /// RX, RY); button_bits packs connected/x plus 15-bit LT/RT trigger
    /// magnitudes. Read by the 1 kHz control loop without locks or allocation.
    axes_bits: AtomicU64,
    button_bits: AtomicU32,
    action_bits: AtomicU32,
}

impl Default for XboxShared {
    fn default() -> Self {
        Self {
            snapshot: RwLock::new(PadSnapshot::default()),
            last_update_ms: AtomicU64::new(0),
            axes_bits: AtomicU64::new(0),
            button_bits: AtomicU32::new(0),
            action_bits: AtomicU32::new(0),
        }
    }
}

fn encode_axis(value: f64) -> u16 {
    let clamped = if value.is_finite() { value.clamp(-1.0, 1.0) } else { 0.0 };
    (clamped * 32767.0).round() as i16 as u16
}

fn decode_axis(bits: u64) -> f64 {
    (bits as u16 as i16) as f64 / 32767.0
}

impl XboxShared {
    fn publish(&self, pad: PadSnapshot, stamp: u64) {
        let axes = (encode_axis(pad.lx) as u64)
            | ((encode_axis(pad.ly) as u64) << 16)
            | ((encode_axis(pad.rx) as u64) << 32)
            | ((encode_axis(pad.ry) as u64) << 48);
        let lt = if pad.lt.is_finite() { pad.lt.clamp(0.0, 1.0) } else { 0.0 };
        let rt = if pad.rt.is_finite() { pad.rt.clamp(0.0, 1.0) } else { 0.0 };
        let mut buttons = ((lt * 32767.0).round() as u32) << 2;
        buttons |= ((rt * 32767.0).round() as u32) << 17;
        if pad.connected { buttons |= 1; }
        if pad.x { buttons |= 2; }
        let actions = (if pad.a { 1_u32 } else { 0 })
            | (if pad.b { 2_u32 } else { 0 })
            | (if pad.y { 4_u32 } else { 0 });
        self.axes_bits.store(axes, Ordering::Relaxed);
        self.button_bits.store(buttons, Ordering::Relaxed);
        self.action_bits.store(actions, Ordering::Relaxed);
        // Release publishes the lock-free copies and the snapshot together.
        self.last_update_ms.store(stamp, Ordering::Release);
    }

    fn update(&self, pad: PadSnapshot) {
        *self.snapshot.write().unwrap() = pad.clone();
        self.publish(pad, now_ms());
    }

    fn mark_bridge_failure(&self, message: String) {
        let name = self.snapshot.read().map(|guard| guard.name.clone()).unwrap_or_default();
        let pad = PadSnapshot {
            connected: false,
            name,
            error: Some(message),
            ..PadSnapshot::default()
        };
        *self.snapshot.write().unwrap() = pad.clone();
        self.publish(pad, now_ms());
    }

    /// Lock-free poll for the realtime callback. Returns the newest copy and
    /// whether it is connected and fresh.
    fn poll_controls(&self, max_age_ms: u64) -> (PadControls, bool) {
        let stamp = self.last_update_ms.load(Ordering::Acquire);
        if stamp == 0 {
            return (PadControls::default(), false);
        }
        let axes = self.axes_bits.load(Ordering::Relaxed);
        let buttons = self.button_bits.load(Ordering::Relaxed);
        let actions = self.action_bits.load(Ordering::Relaxed);
        let age = now_ms().saturating_sub(stamp);
        let connected = buttons & 1 != 0;
        let pad = PadControls {
            lx: decode_axis(axes),
            ly: decode_axis(axes >> 16),
            rx: decode_axis(axes >> 32),
            ry: decode_axis(axes >> 48),
            x: buttons & 2 != 0,
            a: actions & 1 != 0,
            b: actions & 2 != 0,
            y: actions & 4 != 0,
            lt: ((buttons >> 2) & 0x7fff) as f64 / 32767.0,
            rt: ((buttons >> 17) & 0x7fff) as f64 / 32767.0,
        };
        (pad, connected && age <= max_age_ms)
    }

    fn controller_name(&self) -> String {
        self.snapshot
            .read()
            .map(|guard| guard.name.clone())
            .unwrap_or_default()
    }

    fn bridge_error(&self) -> Option<String> {
        self.snapshot
            .read()
            .ok()
            .and_then(|guard| guard.error.clone())
    }
}

#[cfg(windows)]
#[path = "xinput.rs"]
mod xinput;

fn spawn_input(shared: Arc<XboxShared>) -> JoinHandle<()> {
    #[cfg(windows)]
    { xinput::spawn(shared) }
    #[cfg(not(windows))]
    { spawn_bridge(shared, true) }
}

#[cfg(any(not(windows), feature = "fci-timing"))]
fn spawn_bridge(shared: Arc<XboxShared>, no_audio: bool) -> JoinHandle<()> {
    thread::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            use std::ffi::c_void;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentThread() -> *mut c_void;
                fn SetThreadPriority(handle: *mut c_void, level: i32) -> i32;
            }
            // Keep the pipe reader below the realtime control thread.
            unsafe { SetThreadPriority(GetCurrentThread(), -2); } // THREAD_PRIORITY_LOWEST
        }
        let python = std::env::var("FRANKA_PYTHON").unwrap_or_else(|_| "python".to_string());
        let mut command = Command::new(&python);
        command
            .arg("-u")
            .arg("-c")
            .arg(include_str!("../xbox_bridge.py"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if no_audio {
            command.arg("--no-mixer");
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
            command.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        match command.spawn() {
            Ok(mut child) => {
                if let Some(stdout) = child.stdout.take() {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        match serde_json::from_str::<PadSnapshot>(&line) {
                            Ok(pad) => shared.update(pad),
                            Err(_) => continue,
                        }
                    }
                }
                let _ = child.wait();
                shared.mark_bridge_failure("Xbox 输入桥接进程已退出".to_string());
            }
            Err(error) => {
                shared.mark_bridge_failure(format!(
                    "无法启动 Xbox 输入读取进程（需要 PATH 中的 python + pygame）: {error}"
                ));
            }
        }
    })
}

/// Commanded linear speed at full stick deflection (m/s). Edit to tune.
const MAX_LINEAR_SPEED_M_S: f64 = 0.03;
/// Commanded upward lift speed while holding Y (m/s). Edit to tune.
const MAX_VERTICAL_SPEED_M_S: f64 = 0.03;
/// Command-shaping slew rate for linear velocity (m/s^2).
const MAX_LINEAR_ACCEL_M_S2: f64 = 0.15;
/// Commanded angular speed at full deflection (°/s). Edit to tune.
const MAX_ANGULAR_SPEED_DEG_S: f64 = 12.0;
/// Command-shaping slew rate for angular velocity (°/s²).
const MAX_ANGULAR_ACCEL_DEG_S2: f64 = 30.0;
/// Radial stick deadzone (fraction of full deflection).
const STICK_DEADZONE: f64 = 0.12;
/// Reject a stale bridge sample only for input mapping; a missing sample maps
/// to zero target just like a centered stick.
const PAD_STALE_MS: u64 = 350;
/// Jerk is bounded to this multiple of acceleration to keep FCI commands smooth.
const JERK_FACTOR: f64 = 8.0;

/// A/B automatic sequence limits from XboxArm/mapping.py.
const ADVANCE_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSING_TIMEOUT: Duration = Duration::from_secs(5);
const RETURN_TIMEOUT: Duration = Duration::from_secs(12);
const RETURN_TOLERANCE_M: f64 = 0.0001;
/// Conservative braking fraction used to approach the recorded start hard target.
const RETURN_BRAKE_FACTOR: f64 = 0.25;
const LONG_PRESS: Duration = Duration::from_millis(500);
/// Franka Hand, variable object widths. Force is the requested setpoint in N.
const GRIPPER_CLOSE_SPEED_M_S: f64 = 0.1;
const GRIPPER_CLOSE_FORCE_N: f64 = 20.0;
const GRIPPER_OPEN_WIDTH_M: f64 = 0.08;
const GRIPPER_OPEN_SPEED_M_S: f64 = 0.05;
/// Triggers below this are treated as released when checking the neutral pose.
const TRIGGER_RELEASE_THRESHOLD: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoPhase {
    Manual,
    Advance,
    Closing,
    Return,
    Stop,
}

const GRIPPER_INITIALIZING: u8 = 0;
const GRIPPER_READY: u8 = 1;
const GRIPPER_UNAVAILABLE: u8 = 2;
const GRIPPER_RUNTIME_ERROR: u8 = 3;
const GRIPPER_RESULT_BUSY: u8 = 0;
const GRIPPER_RESULT_OK: u8 = 1;
const GRIPPER_RESULT_ERROR: u8 = 2;

struct GripperShared {
    status: AtomicU8,
    open_requested: AtomicBool,
    close_request: AtomicU32,
    close_completed: AtomicU32,
    close_result: AtomicU8,
    stop_requested: AtomicBool,
}

impl Default for GripperShared {
    fn default() -> Self {
        Self {
            status: AtomicU8::new(GRIPPER_INITIALIZING),
            open_requested: AtomicBool::new(false),
            close_request: AtomicU32::new(0),
            close_completed: AtomicU32::new(0),
            close_result: AtomicU8::new(GRIPPER_RESULT_BUSY),
            stop_requested: AtomicBool::new(false),
        }
    }
}

#[path = "hand.rs"]
mod hand;

fn spawn_gripper(ip: String, shared: Arc<GripperShared>) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut gripper = match hand::Hand::connect(&ip) {
            Ok(gripper) => gripper,
            Err(error) => {
                eprintln!("Gripper unavailable: {error}");
                shared.status.store(GRIPPER_UNAVAILABLE, Ordering::Release);
                return;
            }
        };
        shared.status.store(GRIPPER_READY, Ordering::Release);

        let mut handled_sequence = 0_u32;
        let mut opened = false;
        loop {
            if shared.stop_requested.load(Ordering::Acquire) {
                break;
            }
            if shared.open_requested.load(Ordering::Acquire) {
                if !opened {
                    opened = true;
                    if let Err(error) = gripper.open_while_held(&shared) {
                        eprintln!("Gripper opening failed: {error}");
                        shared.status.store(GRIPPER_RUNTIME_ERROR, Ordering::Release);
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            opened = false;
            let sequence = shared.close_request.load(Ordering::Acquire);
            if sequence != handled_sequence {
                handled_sequence = sequence;
                let result = match gripper.grasp(&shared) {
                    Ok(true) => GRIPPER_RESULT_OK,
                    Ok(false) => GRIPPER_RESULT_ERROR,
                    Err(error) => {
                        eprintln!("Gripper grasp failed: {error}");
                        GRIPPER_RESULT_ERROR
                    }
                };
                shared.close_result.store(result, Ordering::Relaxed);
                shared.close_completed.store(sequence, Ordering::Release);
                if result == GRIPPER_RESULT_ERROR {
                    shared.status.store(GRIPPER_RUNTIME_ERROR, Ordering::Release);
                    break;
                }
                continue;
            }
            thread::sleep(Duration::from_millis(5));
        }
    })
}

fn enter_stop(
    reason: &'static str,
    stop_reason: &mut &'static str,
    phase: &mut AutoPhase,
    finishing: &mut bool,
    gripper: &GripperShared,
) {
    if stop_reason.is_empty() {
        *stop_reason = reason;
    }
    *phase = AutoPhase::Stop;
    *finishing = true;
    gripper.open_requested.store(false, Ordering::Release);
    gripper.stop_requested.store(true, Ordering::Release);
}

/// Radial deadzone plus linear amplitude scaling outside the deadzone.
fn stick_radial(x: f64, y: f64) -> (f64, f64) {
    let x = if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
    let y = if y.is_finite() { y.clamp(-1.0, 1.0) } else { 0.0 };
    let radius = x.hypot(y);
    if radius <= STICK_DEADZONE || radius <= 1e-12 {
        (0.0, 0.0)
    } else {
        let gain = ((radius.min(1.0) - STICK_DEADZONE) / (1.0 - STICK_DEADZONE)) / radius;
        (x * gain, y * gain)
    }
}

/// One step of a jerk-limited velocity tracker.
fn track_axis(
    velocity: f64,
    acceleration: f64,
    target: f64,
    accel_limit: f64,
    jerk_limit: f64,
    dt: f64,
) -> (f64, f64) {
    let error = target - velocity;
    let desired_acceleration = if error.abs() < 1e-12 {
        0.0
    } else {
        let magnitude = (2.0 * accel_limit * error.abs()).sqrt().min(accel_limit);
        error.signum() * magnitude
    };
    let delta_a = (desired_acceleration - acceleration).clamp(-jerk_limit * dt, jerk_limit * dt);
    let mut next_a = acceleration + delta_a;
    let mut next_v = velocity + next_a * dt;
    if (target - velocity) * (target - next_v) < 0.0 || (target - next_v).abs() < 1e-12 {
        next_v = target;
        next_a = 0.0;
    }
    (next_v, next_a)
}

struct Step {
    velocity: [f64; 6],
    done: bool,
    armed: bool,
    reason: &'static str,
}

// Both the live callback and the offline input test run this same state machine.
fn controller<'a>(
    quit: &'a AtomicBool,
    gripper: &'a GripperShared,
) -> impl FnMut(PadControls, bool, Option<[f64; 16]>, Duration) -> Step + 'a {
    let mut velocity = [0.0_f64; 6];
    let mut acceleration = [0.0_f64; 6];
    let mut finishing = false;
    let mut phase = AutoPhase::Manual;
    let mut armed = false;
    let mut previous_pad = PadControls::default();
    let mut y_held = Duration::ZERO;
    let mut b_held = Duration::ZERO;
    let mut b_opening = false;
    let mut auto_start = [0.0_f64; 3];
    let mut auto_axis = [0.0_f64; 3];
    let mut auto_since = Instant::now();
    let mut close_sequence = 0_u32;
    let mut stop_reason = "";
    let linear_accel_limit = MAX_LINEAR_ACCEL_M_S2;
    let linear_jerk_limit = linear_accel_limit * JERK_FACTOR;
    let angular_accel_limit = MAX_ANGULAR_ACCEL_DEG_S2.to_radians();
    let angular_jerk_limit = angular_accel_limit * JERK_FACTOR;

    move |pad, fresh, pose_matrix, period| {
        let dt = if period.is_zero() {
            0.001
        } else {
            period.as_secs_f64().clamp(0.0005, 0.01)
        };

        if quit.load(Ordering::Relaxed) && !finishing {
            enter_stop("terminal quit", &mut stop_reason, &mut phase, &mut finishing, gripper);
        }
        let a_edge = fresh && pad.a && !previous_pad.a;
        let was_b = previous_pad.b;
        let was_y = previous_pad.y;
        previous_pad = pad;

        if fresh && pad.x && !finishing {
            enter_stop("X button pressed", &mut stop_reason, &mut phase, &mut finishing, gripper);
        }

        // Only count consecutive valid input. The first sample of a press
        // starts its timer; a lost sample cancels it without producing a tap.
        let manual = phase == AutoPhase::Manual && armed;
        let b_allowed = fresh && !finishing && (manual || phase == AutoPhase::Advance || b_opening);
        let b_tap = b_allowed && was_b && !pad.b && !b_opening
            && b_held.saturating_add(period) < LONG_PRESS;
        if b_allowed && pad.b {
            if was_b {
                b_held = b_held.saturating_add(period);
            }
            if !b_opening && b_held >= LONG_PRESS {
                b_opening = true;
                // A long B cancels ADVANCE and never queues a grasp or a return.
                phase = AutoPhase::Manual;
                armed = false;
                gripper.open_requested.store(true, Ordering::Release);
            }
        } else {
            b_held = Duration::ZERO;
            if b_opening {
                gripper.open_requested.store(false, Ordering::Release);
                b_opening = false;
            }
        }
        y_held = if manual && fresh && !finishing && pad.y && was_y && !pad.b && !was_b {
            y_held.saturating_add(period)
        } else {
            Duration::ZERO
        };

        let position = pose_matrix.map(|matrix| [matrix[12], matrix[13], matrix[14]]);

        let mut norm_x = 0.0_f64;
        let mut norm_y = 0.0_f64;
        let mut lift_up = false;
        let mut tool_rot = [0.0_f64; 3];
        let mut target_linear = [0.0_f64; 3];

        if phase == AutoPhase::Manual {
            if !fresh {
                armed = false;
            } else if !finishing {
                let (slx, sly) = stick_radial(pad.lx, pad.ly);
                let (srx, sry) = stick_radial(pad.rx, pad.ry);
                let neutral = slx == 0.0
                    && sly == 0.0
                    && srx == 0.0
                    && sry == 0.0
                    && !pad.a
                    && !pad.b
                    && !pad.y
                    && pad.lt < TRIGGER_RELEASE_THRESHOLD
                    && pad.rt < TRIGGER_RELEASE_THRESHOLD;
                if !armed {
                    armed = neutral;
                } else if pad.b || was_b {
                    // Pause during B and on release, including a manual tap.
                } else if pad.y {
                    // Suppress stick and trigger targets for a purely vertical lift.
                    lift_up = y_held >= LONG_PRESS;
                } else if a_edge {
                    if let (Some(matrix), Some(start)) = (pose_matrix, position) {
                        let forward = [matrix[8], matrix[9], matrix[10]];
                        let length = forward[0].hypot(forward[1]).hypot(forward[2]);
                        if length.is_finite() && length > 1e-9 {
                            auto_axis = [forward[0] / length, forward[1] / length, forward[2] / length];
                            auto_start = start;
                            auto_since = Instant::now();
                            phase = AutoPhase::Advance;
                        } else {
                            enter_stop("invalid TCP forward axis at A", &mut stop_reason, &mut phase, &mut finishing, gripper);
                        }
                    } else {
                        enter_stop("pose unavailable at A", &mut stop_reason, &mut phase, &mut finishing, gripper);
                    }
                } else {
                    // SDL raw axes are positive toward down/right.
                    norm_x = -sly;
                    norm_y = -slx;
                    tool_rot = [-sry, srx, pad.rt - pad.lt];
                }
            }
        }

        if phase == AutoPhase::Advance {
            if !fresh {
                enter_stop("controller stale during ADVANCE", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if auto_since.elapsed() >= ADVANCE_TIMEOUT {
                enter_stop("ADVANCE timeout", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if position.is_none() {
                enter_stop("pose unavailable during ADVANCE", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if b_tap {
                phase = AutoPhase::Closing;
                auto_since = Instant::now();
                close_sequence = 0;
            }
        }

        if phase == AutoPhase::Closing {
            if !fresh {
                enter_stop("controller stale during CLOSING", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if auto_since.elapsed() >= CLOSING_TIMEOUT {
                enter_stop("CLOSING timeout", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if position.is_none() {
                enter_stop("pose unavailable during CLOSING", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else {
                match gripper.status.load(Ordering::Acquire) {
                    GRIPPER_READY => {
                        if close_sequence == 0 {
                            close_sequence = gripper.close_request.fetch_add(1, Ordering::AcqRel) + 1;
                        }
                        if gripper.close_completed.load(Ordering::Acquire) == close_sequence {
                            match gripper.close_result.load(Ordering::Relaxed) {
                                GRIPPER_RESULT_OK => {
                                    phase = AutoPhase::Return;
                                    auto_since = Instant::now();
                                }
                                GRIPPER_RESULT_ERROR => {
                                    enter_stop("gripper close failed", &mut stop_reason, &mut phase, &mut finishing, gripper);
                                }
                                _ => {}
                            }
                        }
                    }
                    GRIPPER_UNAVAILABLE => {
                        enter_stop("gripper unavailable", &mut stop_reason, &mut phase, &mut finishing, gripper);
                    }
                    GRIPPER_INITIALIZING => {}
                    _ => {
                        enter_stop("gripper runtime error", &mut stop_reason, &mut phase, &mut finishing, gripper);
                    }
                }
            }
        }

        if phase == AutoPhase::Return {
            if !fresh {
                enter_stop("controller stale during RETURN", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if auto_since.elapsed() >= RETURN_TIMEOUT {
                enter_stop("RETURN timeout", &mut stop_reason, &mut phase, &mut finishing, gripper);
            } else if let Some(current) = position {
                let delta = [
                    current[0] - auto_start[0],
                    current[1] - auto_start[1],
                    current[2] - auto_start[2],
                ];
                let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
                let along = delta[0] * auto_axis[0] + delta[1] * auto_axis[1] + delta[2] * auto_axis[2];
                let lateral = [
                    delta[0] - along * auto_axis[0],
                    delta[1] - along * auto_axis[1],
                    delta[2] - along * auto_axis[2],
                ];
                let lateral_distance = lateral[0].hypot(lateral[1]).hypot(lateral[2]);
                if distance <= RETURN_TOLERANCE_M {
                    phase = AutoPhase::Manual;
                    armed = false;
                } else if !distance.is_finite()
                    || lateral_distance > RETURN_TOLERANCE_M
                    || along <= 0.0
                {
                    enter_stop("RETURN deviated from path or crossed start", &mut stop_reason, &mut phase, &mut finishing, gripper);
                } else {
                    let remaining = (along - RETURN_TOLERANCE_M).max(0.0);
                    let speed = (2.0
                        * MAX_LINEAR_ACCEL_M_S2
                        * RETURN_BRAKE_FACTOR
                        * remaining)
                        .sqrt()
                        .min(MAX_LINEAR_SPEED_M_S);
                    target_linear = [
                        -auto_axis[0] * speed,
                        -auto_axis[1] * speed,
                        -auto_axis[2] * speed,
                    ];
                }
            } else {
                enter_stop("pose unavailable during RETURN", &mut stop_reason, &mut phase, &mut finishing, gripper);
            }
        }

        match phase {
            AutoPhase::Manual => {
                if !finishing {
                    target_linear[0] = norm_x.clamp(-1.0, 1.0) * MAX_LINEAR_SPEED_M_S;
                    target_linear[1] = norm_y.clamp(-1.0, 1.0) * MAX_LINEAR_SPEED_M_S;
                    target_linear[2] = if lift_up { MAX_VERTICAL_SPEED_M_S } else { 0.0 };
                }
            }
            AutoPhase::Advance => {
                if !finishing && !pad.b {
                    target_linear = [
                        auto_axis[0] * MAX_LINEAR_SPEED_M_S,
                        auto_axis[1] * MAX_LINEAR_SPEED_M_S,
                        auto_axis[2] * MAX_LINEAR_SPEED_M_S,
                    ];
                }
            }
            AutoPhase::Closing | AutoPhase::Stop => {
                target_linear = [0.0; 3];
            }
            AutoPhase::Return => {
                if finishing {
                    target_linear = [0.0; 3];
                }
            }
        }

        let max_angular_speed = MAX_ANGULAR_SPEED_DEG_S.to_radians();
        let tool_w = [
            tool_rot[0].clamp(-1.0, 1.0) * max_angular_speed,
            tool_rot[1].clamp(-1.0, 1.0) * max_angular_speed,
            tool_rot[2].clamp(-1.0, 1.0) * max_angular_speed,
        ];
        let base_w = if tool_rot == [0.0; 3] {
            [0.0; 3]
        } else if let Some(matrix) = pose_matrix {
            [
                matrix[0] * tool_w[0] + matrix[4] * tool_w[1] + matrix[8] * tool_w[2],
                matrix[1] * tool_w[0] + matrix[5] * tool_w[1] + matrix[9] * tool_w[2],
                matrix[2] * tool_w[0] + matrix[6] * tool_w[1] + matrix[10] * tool_w[2],
            ]
        } else {
            tool_w
        };

        (velocity[0], acceleration[0]) = track_axis(
            velocity[0],
            acceleration[0],
            target_linear[0],
            linear_accel_limit,
            linear_jerk_limit,
            dt,
        );
        (velocity[1], acceleration[1]) = track_axis(
            velocity[1],
            acceleration[1],
            target_linear[1],
            linear_accel_limit,
            linear_jerk_limit,
            dt,
        );
        (velocity[2], acceleration[2]) = track_axis(
            velocity[2],
            acceleration[2],
            target_linear[2],
            linear_accel_limit,
            linear_jerk_limit,
            dt,
        );
        for axis in 0..3 {
            let index = 3 + axis;
            (velocity[index], acceleration[index]) = track_axis(
                velocity[index],
                acceleration[index],
                base_w[axis],
                angular_accel_limit,
                angular_jerk_limit,
                dt,
            );
        }

        let linear_speed = velocity[0].hypot(velocity[1]).hypot(velocity[2]);
        let angular_speed = velocity[3].hypot(velocity[4]).hypot(velocity[5]);
        let peak_accel = acceleration.iter().fold(0.0_f64, |max, value| max.max(value.abs()));
        let done = finishing
            && linear_speed < 0.0005
            && angular_speed < 0.0005
            && peak_accel < 0.005;
        if done {
            velocity = [0.0; 6];
            acceleration = [0.0; 6];
        }
        Step { velocity, done, armed, reason: stop_reason }
    }
}

pub fn run(ip: &str) -> RobotResult<()> {
    println!("scheduling: {}", crate::wasd::boost_scheduling_priority());

    let xbox = Arc::new(XboxShared::default());
    let _bridge = spawn_input(xbox.clone());
    let gripper_ip = std::env::var("FRANKA_GRIPPER_IP").unwrap_or_else(|_| ip.to_string());
    let gripper = Arc::new(GripperShared::default());
    let gripper_thread = spawn_gripper(gripper_ip, gripper.clone());
    let quit = Arc::new(AtomicBool::new(false));
    let raw_guard = crate::wasd::RawModeGuard::new()?;
    let key_listener = crate::wasd::spawn_quit_listener(quit.clone());

    println!("waiting for Xbox controller (Q/Esc/Ctrl+C to quit)...");
    let mut last_error = String::new();
    loop {
        if xbox.poll_controls(PAD_STALE_MS).1 {
            break;
        }
        if quit.load(Ordering::Relaxed) {
            gripper.stop_requested.store(true, Ordering::Release);
            quit.store(true, Ordering::Relaxed);
            let _ = key_listener.join();
            drop(raw_guard);
            return Ok(());
        }
        if let Some(error) = xbox.bridge_error() {
            if error != last_error {
                eprintln!("Xbox bridge: {error}");
                last_error = error;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!("Xbox controller: {}", xbox.controller_name());
    println!("Release sticks, triggers and buttons to arm. If disconnected, quit with Q and restart.");
    println!("LS up/down = forward/back (+/-base X), left/right = left/right (+/-base Y)");
    println!("RS up/down = positive/negative tool X rotation, left/right = positive/negative tool Y rotation");
    println!("RT/LT = positive/negative tool Z rotation; hold Y 0.5 s = vertical lift (+base Z), release to decelerate");
    println!("X or Q/Esc/Ctrl+C = stop & exit");
    println!("A = record start + ADVANCE; tap B in ADVANCE = grasp at {GRIPPER_CLOSE_FORCE_N} N, RETURN on success");
    println!("Hold B 0.5 s in manual or ADVANCE = open gripper, release to stop opening");
    println!(
        "linear {:.1} cm/s @ {:.0} cm/s^2, angular {:.0} deg/s @ {:.0} deg/s^2, deadzone {:.0}%",
        MAX_LINEAR_SPEED_M_S * 100.0,
        MAX_LINEAR_ACCEL_M_S2 * 100.0,
        MAX_ANGULAR_SPEED_DEG_S,
        MAX_ANGULAR_ACCEL_DEG_S2,
        STICK_DEADZONE * 100.0
    );
    println!("manual mode has no software travel/session limits; A/B automatic phases use reference timeouts");

    let mut robot = FrankaEmika::new(ip);
    crate::recover_if_needed(&mut robot)?;
    robot.set_default_behavior()?;

    let mut step = controller(&quit, &gripper);
    let mut stop_reason = "";
    let mut input = InputStats::default();
    #[cfg(feature = "fci-timing")]
    let mut trace = crate::timing::Trace::new(&robot);
    let outcome = robot.control_with::<CartesianVelocityControl<7>, _>(|obs, period| {
        #[cfg(feature = "fci-timing")]
        let entered = Instant::now();
        let (pad, fresh) = xbox.poll_controls(PAD_STALE_MS);
        let pose = obs.flange.meas.pose.as_ref().map(|pose| pose.homo());
        let out = step(pad, fresh, pose, period);
        stop_reason = out.reason;
        input.update(pad, fresh, &out);
        #[cfg(feature = "fci-timing")]
        trace.record(entered, period, Some(fresh), out.velocity);
        (out.velocity, out.done)
    });

    gripper.open_requested.store(false, Ordering::Release);
    gripper.stop_requested.store(true, Ordering::Release);
    quit.store(true, Ordering::Relaxed);
    let _ = key_listener.join();
    drop(raw_guard);
    if gripper.status.load(Ordering::Acquire) == GRIPPER_READY {
        let _ = gripper_thread.join();
    }

    #[cfg(feature = "fci-timing")]
    trace.report("xbox", &outcome);
    input.report();
    match outcome {
        Ok(()) => {
            let after = robot.read_state()?;
            if !stop_reason.is_empty() {
                println!("auto sequence stop reason: {stop_reason}");
            }
            println!("session ended (robot_mode: {:?})", after.robot_mode);
            println!("last_motion_errors: {:?}", after.last_motion_errors);
            Ok(())
        }
        Err(error) => {
            eprintln!("xbox session failed: {error:?}");
            if let Ok(after) = robot.read_state() {
                println!("robot_mode: {:?}", after.robot_mode);
                println!("current_errors: {:?}", after.current_errors);
                println!("last_motion_errors: {:?}", after.last_motion_errors);
            }
            Err(error)
        }
    }
}

/// Limited live communication test. Never call the normal jog, gripper, setup
/// or recovery paths here. The controller is sampled only for its timing load.
#[cfg(feature = "fci-timing")]
pub(crate) fn probe_zero(ip: &str, variant: &str) -> RobotResult<()> {
    use franka_rust::types::robot_state::RobotMode;
    use robot_behavior::RobotException;

    let reject = |msg: &str| RobotException::CommandException(msg.to_owned());
    let with_pad = variant != "baseline";
    let pad = Arc::new(XboxShared::default());
    if with_pad {
        let _bridge = if variant == "xinput" {
            spawn_input(pad.clone())
        } else {
            spawn_bridge(pad.clone(), variant == "xbox-noaudio")
        };
        let wait = Instant::now();
        while !pad.poll_controls(PAD_STALE_MS).1 {
            if wait.elapsed() > Duration::from_secs(4) {
                return Err(reject("No live Xbox samples; no control started"));
            }
            thread::sleep(Duration::from_millis(20));
        }
        println!("Input load only: {}", pad.controller_name());
    }
    let mut robot = FrankaEmika::new(ip);
    let scheduling = crate::wasd::boost_scheduling_priority();
    println!("Zero Cartesian velocity only, 6 s maximum command window. {scheduling}");
    for _ in 0..20 {
        let state = robot.read_state()?;
        if state.robot_mode != RobotMode::Idle || state.current_errors.is_some()
            || state.dq.iter().any(|v| !v.is_finite() || v.abs() > 0.01)
        {
            return Err(reject(&format!(
                "Preflight rejected: mode={:?}, errors={:?}, dq={:?}; no recovery or control attempted",
                state.robot_mode, state.current_errors, state.dq
            )));
        }
    }
    let mut trace = crate::timing::Trace::new(&robot);
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut stale = false;
    let result = robot.control_with::<CartesianVelocityControl<7>, _>(|_, period| {
        let entered = Instant::now();
        let fresh = with_pad.then(|| pad.poll_controls(PAD_STALE_MS).1);
        stale = fresh == Some(false);
        let cmd = [0.0_f64; 6];
        trace.record(entered, period, fresh, cmd);
        (cmd, stale || entered >= deadline)
    });
    trace.report(&format!("zero-{variant}"), &result);
    result?;
    let after = robot.read_state()?;
    println!("end mode={:?} last={:?}", after.robot_mode, after.last_motion_errors);
    if stale || after.robot_mode != RobotMode::Idle {
        return Err(reject("Probe stopped early or robot did not return to Idle"));
    }
    Ok(())
}

#[derive(Default)]
struct InputStats {
    fresh: u64,
    armed: u64,
    y: u64,
    b: u64,
    axes: [f64; 6],
    moving: u64,
}

impl InputStats {
    fn update(&mut self, p: PadControls, fresh: bool, step: &Step) {
        self.moving += u64::from(step.velocity != [0.0; 6]);
        if !fresh { return; }
        self.fresh += 1;
        self.armed += u64::from(step.armed);
        self.y += u64::from(p.y);
        self.b += u64::from(p.b);
        for (peak, value) in self.axes.iter_mut().zip([p.lx, p.ly, p.rx, p.ry, p.lt, p.rt]) {
            *peak = peak.max(value.abs());
        }
    }

    fn report(&self) {
        println!("Xbox input: fresh={} armed={} Y={} B={} peak |LX LY RX RY LT RT|={:.3?} nonzero={}",
            self.fresh, self.armed, self.y, self.b, self.axes, self.moving);
    }
}

// No robot, gripper or network connection. All outputs are discarded.
pub(crate) fn pad_test() -> RobotResult<()> {
    println!("OFFLINE input test (90 s). No robot connection. Hold Y or B for 0.5 s. X exits.");
    let xbox = Arc::new(XboxShared::default());
    let _bridge = spawn_input(xbox.clone());
    let quit = AtomicBool::new(false);
    let gripper = GripperShared::default();
    let mut step = controller(&quit, &gripper);
    let mut input = InputStats::default();
    let start = Instant::now();
    let mut next = start;
    let mut last = start;
    let mut moving = false;
    let mut identified = false;
    let pose = [1.,0.,0.,0., 0.,1.,0.,0., 0.,0.,1.,0., 0.,0.,0.,1.];
    while start.elapsed() < Duration::from_secs(90) {
        let now = Instant::now();
        let (p, fresh) = xbox.poll_controls(PAD_STALE_MS);
        if fresh && !identified {
            println!("Xbox controller: {}", xbox.controller_name());
            identified = true;
        }
        let out = step(p, fresh, Some(pose), now - last);
        last = now;
        input.update(p, fresh, &out);
        let active = out.velocity != [0.; 6];
        if now >= next || active != moving {
            println!("{:5.1}s fresh={} armed={} LS={:+.2},{:+.2} RS={:+.2},{:+.2} LT={:.2} RT={:.2} A={} B={} Y={} simulated_motion={} simulated_open={}",
                start.elapsed().as_secs_f32(),fresh,out.armed,p.lx,p.ly,p.rx,p.ry,p.lt,p.rt,p.a,p.b,p.y,active,
                gripper.open_requested.load(Ordering::Acquire));
            moving = active;
            next = now + Duration::from_millis(150);
        }
        if out.done {break;}
        if let Some(error) = xbox.bridge_error() {
            eprintln!("Xbox bridge: {error}");
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    input.report();
    if let Some(error) = xbox.bridge_error() {
        return Err(robot_behavior::RobotException::CommandException(error));
    }
    Ok(())
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn requires_centering_then_maps_stick_and_rejects_stale_input() {
        let xbox = XboxShared::default();
        let quit = AtomicBool::new(false);
        let grip = GripperShared::default();
        let mut step = controller(&quit, &grip);
        let mut tick = |ly: f64, stamp: u64| {
            xbox.publish(PadSnapshot { connected: true, ly, ..Default::default() }, stamp);
            let (pad, fresh) = xbox.poll_controls(PAD_STALE_MS);
            step(pad, fresh, None, Duration::from_millis(1))
        };
        assert!(!tick(-1.0, now_ms()).armed);
        assert!(tick(0.0, now_ms()).armed);
        assert!(tick(-1.0, now_ms()).velocity[0] > 0.);
        assert!(!tick(-1.0, now_ms() - PAD_STALE_MS - 1).armed);
        assert!(!tick(-1.0, now_ms()).armed);
    }

    #[test]
    fn lift_and_exit() {
        let quit = AtomicBool::new(false);
        let grip = GripperShared::default();
        let mut step = controller(&quit, &grip);
        let dt = Duration::from_millis(1);
        assert!(step(PadControls::default(), true, None, dt).armed);
        let held = PadControls { y: true, ..Default::default() };
        for _ in 0..LONG_PRESS.as_millis() {
            assert_eq!(step(held, true, None, dt).velocity, [0.0; 6]);
        }
        let out = step(held, true, None, dt);
        assert!(out.velocity[2] > 0.);
        let out = step(PadControls { x: true, ..Default::default() }, true, None, dt);
        assert_eq!(out.reason, "X button pressed");
        assert!(out.done);
    }
}
