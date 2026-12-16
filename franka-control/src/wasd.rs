//! Interactive WASD Cartesian jogging for a Franka Panda through FCI.
//!
//! W / S move the flange forward / backward along the robot base +X / -X.
//! A / D move the flange left / right along the robot base +Y / -Y.
//! Q, Esc, Ctrl+C or key release commands zero velocity. Only base-frame X/Y
//! velocity is commanded; height and orientation stay unchanged.
//!
//! There are no software travel limits, session timeout, stale-key watchdog or
//! preflight mode/velocity checks here. The robot's own safety system and FCI
//! controller remain fully active.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use franka_rust::FrankaEmika;
use robot_behavior::{Robot, RobotException, RobotResult, behavior::*};

/// Commanded horizontal jog speed (m/s). Edit this constant to change it.
const MAX_SPEED_M_S: f64 = 0.1;
/// Command-shaping slew rate for the velocity ramp (m/s^2).
const MAX_ACCEL_M_S2: f64 = 0.15;

const KEY_W: u8 = 1 << 0;
const KEY_S: u8 = 1 << 1;
const KEY_A: u8 = 1 << 2;
const KEY_D: u8 = 1 << 3;

#[cfg(windows)]
pub(crate) fn boost_scheduling_priority() -> String {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn SetPriorityClass(handle: *mut c_void, class: u32) -> i32;
        fn SetThreadPriority(handle: *mut c_void, level: i32) -> i32;
    }

    const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;
    const REALTIME_PRIORITY_CLASS: u32 = 0x0000_0100;
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;

    unsafe {
        let process = GetCurrentProcess();
        let class = if SetPriorityClass(process, REALTIME_PRIORITY_CLASS) != 0 {
            "Realtime"
        } else if SetPriorityClass(process, HIGH_PRIORITY_CLASS) != 0 {
            "High"
        } else {
            "unchanged"
        };
        let thread_ok = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) != 0;
        format!("Windows process priority {class}, time-critical control thread {thread_ok}")
    }
}

#[cfg(not(windows))]
pub(crate) fn boost_scheduling_priority() -> String {
    "scheduling priority is only adjusted on Windows".to_string()
}

pub(crate) struct RawModeGuard;

impl RawModeGuard {
    pub(crate) fn new() -> RobotResult<Self> {
        terminal::enable_raw_mode()
            .map_err(|error| RobotException::CommandException(format!("raw mode: {error}")))?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

fn spawn_keyboard_listener(
    keys: Arc<AtomicU8>,
    quit: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut pressed: HashSet<char> = HashSet::new();
        while !quit.load(Ordering::Relaxed) {
            if event::poll(Duration::from_millis(10)).unwrap_or(false) {
                loop {
                    match event::read() {
                        Ok(Event::Key(key)) => {
                            let control = key.modifiers.contains(KeyModifiers::CONTROL);
                            match key.code {
                                KeyCode::Esc => quit.store(true, Ordering::Relaxed),
                                KeyCode::Char(c) => {
                                    let lower = c.to_ascii_lowercase();
                                    if control && lower == 'c' {
                                        quit.store(true, Ordering::Relaxed);
                                    } else if lower == 'q' {
                                        quit.store(true, Ordering::Relaxed);
                                    } else if matches!(lower, 'w' | 'a' | 's' | 'd') {
                                        match key.kind {
                                            KeyEventKind::Press | KeyEventKind::Repeat => {
                                                pressed.insert(lower);
                                            }
                                            KeyEventKind::Release => {
                                                pressed.remove(&lower);
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        Ok(_) => {}
                        Err(_) => {
                            quit.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                    if !event::poll(Duration::ZERO).unwrap_or(false) {
                        break;
                    }
                }
            }

            let mut mask = 0_u8;
            for key in &pressed {
                mask |= match key {
                    'w' => KEY_W,
                    's' => KEY_S,
                    'a' => KEY_A,
                    'd' => KEY_D,
                    _ => 0,
                };
            }
            keys.store(mask, Ordering::Relaxed);
        }
        keys.store(0, Ordering::Relaxed);
    })
}

/// Listen only for quit keys; used by the direct Xbox controller mode.
pub(crate) fn spawn_quit_listener(quit: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        while !quit.load(Ordering::Relaxed) {
            if event::poll(Duration::from_millis(10)).unwrap_or(false) {
                loop {
                    match event::read() {
                        Ok(Event::Key(key)) => {
                            let control = key.modifiers.contains(KeyModifiers::CONTROL);
                            let quit_key = key.code == KeyCode::Esc
                                || matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'q'))
                                || (control && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'c')));
                            if quit_key {
                                quit.store(true, Ordering::Relaxed);
                            }
                        }
                        Ok(_) => {}
                        Err(_) => {
                            quit.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                    if !event::poll(Duration::ZERO).unwrap_or(false) {
                        break;
                    }
                }
            }
        }
    })
}

pub fn selftest_mask(spec: &str) -> u8 {
    match spec.to_ascii_lowercase().as_str() {
        "s" => KEY_S,
        "a" => KEY_A,
        "d" => KEY_D,
        _ => KEY_W,
    }
}

fn spawn_selftest(keys: Arc<AtomicU8>, quit: Arc<AtomicBool>, mask: u8) -> JoinHandle<()> {
    thread::spawn(move || {
        // Short, slow pulse used only to validate the channel.
        thread::sleep(Duration::from_millis(120));
        keys.store(mask, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(420));
        keys.store(0, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(450));
        quit.store(true, Ordering::Relaxed);
    })
}

pub fn run(ip: &str, selftest: Option<u8>) -> RobotResult<()> {
    println!("scheduling: {}", boost_scheduling_priority());
    let mut robot = FrankaEmika::new(ip);
    let initial = robot.read_state()?;
    let start = initial.pose_o_to_ee;
    let start_pos = [start[12], start[13], start[14]];
    println!(
        "start flange position [x, y, z] m: [{:.4}, {:.4}, {:.4}]",
        start_pos[0], start_pos[1], start_pos[2]
    );
    println!("W = forward (+base X)   S = backward (-base X)");
    println!("A = left    (+base Y)   D = right    (-base Y)");
    println!(
        "speed {:.1} cm/s, accel {:.2} m/s^2, no software travel/session limits; Q/Esc/Ctrl+C = stop & quit",
        MAX_SPEED_M_S * 100.0,
        MAX_ACCEL_M_S2
    );

    crate::recover_if_needed(&mut robot)?;
    robot.set_default_behavior()?;

    let keys = Arc::new(AtomicU8::new(0));
    let quit = Arc::new(AtomicBool::new(false));
    let raw_guard = if selftest.is_some() {
        None
    } else {
        Some(RawModeGuard::new()?)
    };
    let input_thread = if let Some(mask) = selftest {
        spawn_selftest(keys.clone(), quit.clone(), mask)
    } else {
        spawn_keyboard_listener(keys.clone(), quit.clone())
    };

    let mut velocity = [0.0_f64; 6];
    let mut finishing = false;
    let mut max_speed_seen = 0.0_f64;

    #[cfg(feature = "fci-timing")]
    let mut trace = crate::timing::Trace::new(&robot);
    let outcome = robot.control_with::<CartesianVelocityControl<7>, _>(|_obs, period| {
        #[cfg(feature = "fci-timing")]
        let entered = std::time::Instant::now();
        let dt = if period.is_zero() {
            0.001
        } else {
            period.as_secs_f64().clamp(0.0005, 0.01)
        };

        if quit.load(Ordering::Relaxed) {
            finishing = true;
        }
        let mask = if finishing { 0 } else { keys.load(Ordering::Relaxed) };

        let mut desired_x = 0.0_f64;
        let mut desired_y = 0.0_f64;
        if mask & KEY_W != 0 {
            desired_x += MAX_SPEED_M_S;
        }
        if mask & KEY_S != 0 {
            desired_x -= MAX_SPEED_M_S;
        }
        if mask & KEY_A != 0 {
            desired_y += MAX_SPEED_M_S;
        }
        if mask & KEY_D != 0 {
            desired_y -= MAX_SPEED_M_S;
        }

        let max_dv = MAX_ACCEL_M_S2 * dt;
        for (axis, target) in [(0, desired_x), (1, desired_y)] {
            let delta_v = (target - velocity[axis]).clamp(-max_dv, max_dv);
            velocity[axis] += delta_v;
        }
        velocity[2..6].fill(0.0);

        let speed = velocity[0].hypot(velocity[1]);
        max_speed_seen = max_speed_seen.max(speed);
        let done = finishing && speed < 0.0005;
        if done {
            velocity = [0.0; 6];
        }
        #[cfg(feature = "fci-timing")]
        trace.record(entered, period, None, velocity);
        (velocity, done)
    });

    quit.store(true, Ordering::Relaxed);
    let _ = input_thread.join();
    drop(raw_guard);

    #[cfg(feature = "fci-timing")]
    trace.report("wasd", &outcome);
    match outcome {
        Ok(()) => {
            let after = robot.read_state()?;
            let end = after.pose_o_to_ee;
            println!("session ended (robot_mode: {:?})", after.robot_mode);
            println!(
                "flange position change: dx {:+.4} m, dy {:+.4} m, dz {:+.4} m (max commanded speed {:.3} m/s)",
                end[12] - start_pos[0],
                end[13] - start_pos[1],
                end[14] - start_pos[2],
                max_speed_seen
            );
            println!("last_motion_errors: {:?}", after.last_motion_errors);
            Ok(())
        }
        Err(error) => {
            eprintln!("jog session failed: {error:?}");
            if let Ok(after) = robot.read_state() {
                println!("robot_mode: {:?}", after.robot_mode);
                println!("current_errors: {:?}", after.current_errors);
                println!("last_motion_errors: {:?}", after.last_motion_errors);
            }
            Err(error)
        }
    }
}
