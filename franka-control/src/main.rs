//! Minimal Franka Panda FCI console built on `franka_rust` + `robot_behavior`.
//!
//! `status` is read-only. `nudge` is deliberately small and slow: one joint,
//! at most 0.05 rad, only when the robot reports Idle and is stationary.
//! Before any motion: FCI active in Desk, brakes released, user-stop released,
//! workspace clear, emergency stop within reach.

#[cfg(feature = "fci-timing")]
mod timing;
mod wasd;
mod xbox;

use franka_rust::{FrankaEmika, types::robot_state::RobotMode};
use robot_behavior::{Robot, RobotException, RobotResult, behavior::*};
use std::time::{Duration, Instant};

const DEFAULT_ROBOT_IP: &str = "172.16.0.2";
const MAX_NUDGE_RAD: f64 = 0.05;
const MAX_ADVANCE_RAD: f64 = 0.5;
const MAX_START_SPEED_RAD_S: f64 = 0.02;
const MIN_SCALE: f64 = 0.01;
const MAX_SCALE: f64 = 0.5;

fn usage() -> &'static str {
    "usage:\n  franka-control status [robot_ip]\n  franka-control raw [robot_ip]\n  franka-control recover [robot_ip]\n  franka-control nudge <joint 1-7> <delta_rad> <speed_scale 0.01-0.5> [robot_ip]\n  franka-control advance <joint 1-7> <total_delta_rad> <max_step_rad> <step_seconds> [robot_ip]\n  franka-control hold [cycles] [robot_ip]\n  franka-control ramp <joint 1-7> <delta_rad> <cycles 50-5000> [robot_ip]\n  franka-control wasd [robot_ip]          interactive Cartesian jog (W/A/S/D, Q/Esc/Ctrl+C quit)\n  franka-control wasd --selftest [robot_ip]\n  franka-control pad-test               offline controller check, no robot connection\n  franka-control xbox [robot_ip]          direct Xbox controller Cartesian jog (X or Q/Esc/Ctrl+C stop)"
}


fn read_state(robot: &mut FrankaEmika) -> RobotResult<franka_rust::types::robot_state::RobotState> {
    robot.read_state()
}

/// Clear any latched abnormal robot mode (Reflex / Reflux) with Franka's own
/// automatic error recovery before a control session starts. This sends no
/// motion command; a robot already in Idle is left untouched.
pub(crate) fn recover_if_needed(robot: &mut FrankaEmika) -> RobotResult<()> {
    match robot.read_state() {
        Ok(before) if before.robot_mode == RobotMode::Idle => return Ok(()),
        Ok(before) => println!(
            "robot_mode is {:?}: running automatic error recovery before start...",
            before.robot_mode
        ),
        Err(error) => println!(
            "robot state read reported {error:?}: running automatic error recovery before start..."
        ),
    }
    // The recovery RPC can report the latched error even when it clears it;
    // verify by re-reading state until the robot reports Idle.
    let _ = robot.automatic_error_recovery();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(state) = robot.read_state() {
            if state.robot_mode == RobotMode::Idle {
                println!("automatic error recovery complete: robot_mode Idle");
                return Ok(());
            }
        }
    }
    let state = robot.read_state()?;
    println!("automatic error recovery ended with robot_mode {:?}", state.robot_mode);
    Ok(())
}

fn print_state(state: &franka_rust::types::robot_state::RobotState) {
    println!("robot_mode: {:?}", state.robot_mode);
    println!("joint q [rad]: {:?}", state.q);
    println!("joint dq [rad/s]: {:?}", state.dq);
    println!(
        "control_command_success_rate: {:.3}",
        state.control_command_success_rate
    );
}

fn main() -> RobotResult<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("{}", usage());
        std::process::exit(2);
    };

    match command {
        "pad-test" if args.len() == 1 => xbox::pad_test(),
        #[cfg(feature = "fci-timing")]
        "probe-zero" if args.len() == 3 && matches!(args[1].as_str(), "baseline" | "xbox" | "xbox-noaudio" | "xinput") => {
            xbox::probe_zero(&args[2], &args[1])
        }
        "status" => {
            let ip = args.get(1).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            let mut robot = FrankaEmika::new(ip);
            let state = read_state(&mut robot)?;
            print_state(&state);
            Ok(())
        }
        "raw" => {
            let ip = args.get(1).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            let mut robot = FrankaEmika::new(ip);
            let state = robot.read_state()?;
            print_state(&state);
            println!("current_errors: {:?}", state.current_errors);
            println!("last_motion_errors: {:?}", state.last_motion_errors);
            println!("joint_contact: {:?}", state.joint_contact);
            println!("cartesian_contact: {:?}", state.cartesian_contact);
            println!("joint_collision: {:?}", state.joint_collision);
            println!("cartesian_collision: {:?}", state.cartesian_collision);
            println!("force_ext_in_k [Fx,Fy,Fz,Tx,Ty,Tz]: {:?}", state.force_ext_in_k);
            println!("force_ext_in_o [Fx,Fy,Fz,Tx,Ty,Tz]: {:?}", state.force_ext_in_o);
            println!("tau_j [Nm]: {:?}", state.tau_j);
            println!("tau_j_d [Nm]: {:?}", state.tau_j_d);
            println!("desired q_d [rad]: {:?}", state.q_d);
            let p = state.pose_o_to_ee;
            println!(
                "flange pose O_T_EE position [x,y,z] m: [{:.4}, {:.4}, {:.4}]",
                p[12], p[13], p[14]
            );
            Ok(())
        }
        "recover" => {
            let ip = args.get(1).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            let mut robot = FrankaEmika::new(ip);
            println!("sending automatic error recovery (no motion command)...");
            robot.automatic_error_recovery()?;
            std::thread::sleep(std::time::Duration::from_millis(800));
            let state = read_state(&mut robot)?;
            print_state(&state);
            println!("last_motion_errors: {:?}", state.last_motion_errors);
            Ok(())
        }
        "nudge" => {
            if args.len() < 4 || args.len() > 5 {
                eprintln!("{}", usage());
                std::process::exit(2);
            }
            let joint_number: usize = args[1].parse().unwrap_or(0);
            let delta: f64 = args[2].parse().unwrap_or(f64::NAN);
            let scale: f64 = args[3].parse().unwrap_or(f64::NAN);
            let ip = args.get(4).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            run_nudge(joint_number, delta, scale, ip)
        }
        "xbox" => {
            let ip = args.get(1).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            xbox::run(ip)
        }
        "wasd" => {
            let mut selftest = None;
            let mut ip = DEFAULT_ROBOT_IP;
            for arg in &args[1..] {
                if let Some(spec) = arg.strip_prefix("--selftest") {
                    selftest = Some(wasd::selftest_mask(spec.trim_start_matches('-')));
                } else if !arg.starts_with("--") {
                    ip = arg.as_str();
                }
            }
            wasd::run(ip, selftest)
        }
        "hold" => {
            let cycles: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(500);
            let ip = args.get(2).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            run_hold(cycles, ip)
        }
        "ramp" => {
            if args.len() < 4 || args.len() > 5 {
                eprintln!("{}", usage());
                std::process::exit(2);
            }
            let joint_number: usize = args[1].parse().unwrap_or(0);
            let delta: f64 = args[2].parse().unwrap_or(f64::NAN);
            let cycles: usize = args[3].parse().unwrap_or(0);
            let ip = args.get(4).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            run_ramp(joint_number, delta, cycles, ip)
        }
        "advance" => {
            if args.len() < 5 || args.len() > 6 {
                eprintln!("{}", usage());
                std::process::exit(2);
            }
            let joint_number: usize = args[1].parse().unwrap_or(0);
            let total: f64 = args[2].parse().unwrap_or(f64::NAN);
            let max_step: f64 = args[3].parse().unwrap_or(f64::NAN);
            let step_seconds: f64 = args[4].parse().unwrap_or(f64::NAN);
            let ip = args.get(5).map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
            run_advance(joint_number, total, max_step, step_seconds, ip)
        }
        _ => {
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    }
}

fn invalid(message: impl Into<String>) -> RobotException {
    RobotException::CommandException(message.into())
}

/// Minimum-jerk trajectory sampled every millisecond: zero velocity,
/// acceleration and jerk at both ends, maximum normalized speed 1.875.
fn minimum_jerk_path(start: [f64; 7], target: [f64; 7], duration: Duration) -> Vec<[f64; 7]> {
    let steps = ((duration.as_secs_f64() * 1000.0).round() as usize).max(2);
    let mut path = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let u = k as f64 / steps as f64;
        let s = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
        let mut q = start;
        for i in 0..7 {
            q[i] = start[i] + (target[i] - start[i]) * s;
        }
        path.push(q);
    }
    path
}

fn check_ready_to_move(state: &franka_rust::types::robot_state::RobotState) -> RobotResult<()> {
    if state.robot_mode != RobotMode::Idle {
        return Err(invalid(format!(
            "refusing to move: robot_mode is {:?}, expected Idle",
            state.robot_mode
        )));
    }
    let max_speed = state.dq.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if max_speed > MAX_START_SPEED_RAD_S {
        return Err(invalid(format!(
            "refusing to move: robot is not stationary (max |dq| = {max_speed:.4} rad/s)"
        )));
    }
    Ok(())
}

/// Move one joint by `total` radians in short minimum-jerk segments.
/// Each segment is a complete FCI motion session; there is no continuous
/// session longer than `step_seconds`, which keeps timing demands modest on
/// non-realtime Windows hosts.
fn run_advance(
    joint_number: usize,
    total: f64,
    max_step: f64,
    step_seconds: f64,
    ip: &str,
) -> RobotResult<()> {
    if !(1..=7).contains(&joint_number) {
        return Err(invalid("joint number must be 1..=7"));
    }
    if !total.is_finite() || total == 0.0 || total.abs() > MAX_ADVANCE_RAD {
        return Err(invalid(format!(
            "total delta must be finite, non-zero and at most {MAX_ADVANCE_RAD} rad in magnitude"
        )));
    }
    if !max_step.is_finite() || max_step <= 0.0 || max_step > MAX_NUDGE_RAD {
        return Err(invalid(format!(
            "max step must be within (0, {MAX_NUDGE_RAD}] rad"
        )));
    }
    if !step_seconds.is_finite() || !(0.05..=2.0).contains(&step_seconds) {
        return Err(invalid("step seconds must be within 0.05..=2.0"));
    }

    let index = joint_number - 1;
    let mut robot = FrankaEmika::new(ip);
    let initial = read_state(&mut robot)?;
    print_state(&initial);
    check_ready_to_move(&initial)?;

    let final_target_q = initial.q[index] + total;
    let min = FrankaEmika::JOINT_MIN[index];
    let max = FrankaEmika::JOINT_MAX[index];
    if !(min..=max).contains(&final_target_q) {
        return Err(invalid(format!(
            "refusing to move: target {final_target_q:.5} rad for joint {joint_number} is outside [{min}, {max}]"
        )));
    }

    println!(
        "advance plan: joint {joint_number} {:.5} -> {:.5} rad ({:+.4} rad = {:+.2} deg) in steps <= {max_step} rad, {step_seconds}s each",
        initial.q[index],
        final_target_q,
        total,
        total.to_degrees()
    );

    robot.set_default_behavior()?;
    let mut completed = 0.0_f64;
    let mut step_no = 0usize;
    while (completed.abs() + 1e-9) < total.abs() {
        step_no += 1;
        let state = read_state(&mut robot)?;
        check_ready_to_move(&state)?;
        let remaining = total - completed;
        let step = remaining.clamp(-max_step, max_step);
        let mut target = state.q;
        target[index] += step;
        // Start from the controller's current desired position to avoid an
        // initial target jump, then move to the new target.
        let start = state.q_d;
        let path = minimum_jerk_path(
            start,
            target,
            Duration::from_secs_f64(step_seconds.max(0.01)),
        );
        println!(
            "step {step_no}: q[{joint_number}] {:.5} -> {:.5} rad (command {step:+.5}), {} trajectory points",
            state.q[index],
            target[index],
            path.len()
        );
        let started = Instant::now();
        match robot.move_traj::<JointSpace<7>>(path) {
            Ok(()) => {
                println!(
                    "step {step_no}: ok after {:.3}s",
                    started.elapsed().as_secs_f64()
                );
            }
            Err(error) => {
                eprintln!(
                    "step {step_no}: FAILED after {:.3}s: {error:?}",
                    started.elapsed().as_secs_f64()
                );
                if let Ok(after_error) = read_state(&mut robot) {
                    print_state(&after_error);
                    println!("last_motion_errors: {:?}", after_error.last_motion_errors);
                }
                return Err(error);
            }
        }
        completed += step;
        std::thread::sleep(Duration::from_millis(120));
    }

    let after = read_state(&mut robot)?;
    print_state(&after);
    println!(
        "joint {joint_number} total measured change: {:+.5} rad (requested {:+.5})",
        after.q[index] - initial.q[index],
        total
    );
    Ok(())
}

fn run_ramp(joint_number: usize, delta: f64, cycles: usize, ip: &str) -> RobotResult<()> {
    if !(1..=7).contains(&joint_number) {
        return Err(invalid("joint number must be 1..=7"));
    }
    if !delta.is_finite() || delta == 0.0 || delta.abs() > MAX_NUDGE_RAD {
        return Err(invalid(format!(
            "delta must be finite, non-zero and at most {MAX_NUDGE_RAD} rad in magnitude"
        )));
    }
    if !(50..=5000).contains(&cycles) {
        return Err(invalid("cycles must be within 50..=5000"));
    }
    let index = joint_number - 1;
    let mut robot = FrankaEmika::new(ip);
    let state = read_state(&mut robot)?;
    check_ready_to_move(&state)?;
    let start = state.q_d;
    let mut target = start;
    target[index] += delta;
    if !(FrankaEmika::JOINT_MIN[index]..=FrankaEmika::JOINT_MAX[index]).contains(&target[index]) {
        return Err(invalid("target outside joint limits"));
    }
    println!(
        "ramp test: joint {joint_number} {:.5} -> {:.5} rad in {cycles} cycles ({:.3}s), start from q_d",
        start[index],
        target[index],
        cycles as f64 / 1000.0
    );
    let mut count = 0usize;
    let mut last = Instant::now();
    let mut max_gap = 0.0_f64;
    let started = Instant::now();
    let result = robot.control_with::<JointPositionControl<7>, _>(|_obs, _| {
        let now = Instant::now();
        let gap = now.duration_since(last).as_secs_f64();
        max_gap = max_gap.max(gap);
        last = now;
        count += 1;
        let u = (count as f64 / cycles as f64).min(1.0);
        let s = if u >= 1.0 {
            1.0
        } else {
            u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
        };
        let mut q = start;
        for i in 0..7 {
            q[i] = start[i] + (target[i] - start[i]) * s;
        }
        (q, count >= cycles)
    });
    println!(
        "ramp cycles sent: {count}, wall {:.3}s, max inter-cycle gap {:.2}ms",
        started.elapsed().as_secs_f64(),
        max_gap * 1000.0
    );
    match result {
        Ok(()) => {
            println!("ramp returned Ok");
            let after = read_state(&mut robot)?;
            print_state(&after);
            Ok(())
        }
        Err(error) => {
            eprintln!("ramp failed at cycle {count}: {error:?}");
            if let Ok(after_error) = read_state(&mut robot) {
                print_state(&after_error);
                println!("last_motion_errors: {:?}", after_error.last_motion_errors);
            }
            Err(error)
        }
    }
}

fn run_hold(cycles: usize, ip: &str) -> RobotResult<()> {
    let mut robot = FrankaEmika::new(ip);
    let state = read_state(&mut robot)?;
    check_ready_to_move(&state)?;
    println!("hold test: {cycles} cycles, keeping current desired joint positions");
    let mut count = 0usize;
    let mut last = Instant::now();
    let mut max_gap = 0.0_f64;
    let started = Instant::now();
    let result = robot.control_with::<JointPositionControl<7>, _>(|obs, _| {
        let now = Instant::now();
        let gap = now.duration_since(last).as_secs_f64();
        max_gap = max_gap.max(gap);
        last = now;
        count += 1;
        let q = obs.des.q.or(obs.meas.q).unwrap();
        (q, count >= cycles)
    });
    println!(
        "hold finished after {} cycles, {:.3}s wall, max inter-cycle gap {:.2}ms",
        count,
        started.elapsed().as_secs_f64(),
        max_gap * 1000.0
    );
    match result {
        Ok(()) => {
            println!("hold returned Ok");
            Ok(())
        }
        Err(error) => {
            eprintln!("hold failed: {error:?}");
            if let Ok(after_error) = read_state(&mut robot) {
                print_state(&after_error);
                println!("last_motion_errors: {:?}", after_error.last_motion_errors);
            }
            Err(error)
        }
    }
}

fn run_nudge(joint_number: usize, delta: f64, scale: f64, ip: &str) -> RobotResult<()> {
    if !(1..=7).contains(&joint_number) {
        return Err(invalid("joint number must be 1..=7"));
    }
    if !delta.is_finite() || delta == 0.0 || delta.abs() > MAX_NUDGE_RAD {
        return Err(invalid(format!(
            "delta must be finite, non-zero and at most {MAX_NUDGE_RAD} rad in magnitude"
        )));
    }
    if !scale.is_finite() || !(MIN_SCALE..=MAX_SCALE).contains(&scale) {
        return Err(invalid(format!(
            "speed scale must be within {MIN_SCALE}..={MAX_SCALE}"
        )));
    }

    let mut robot = FrankaEmika::new(ip);
    let state = read_state(&mut robot)?;
    print_state(&state);

    if state.robot_mode != RobotMode::Idle {
        return Err(invalid(format!(
            "refusing to move: robot_mode is {:?}, expected Idle",
            state.robot_mode
        )));
    }
    let max_speed = state.dq.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if max_speed > MAX_START_SPEED_RAD_S {
        return Err(invalid(format!(
            "refusing to move: robot is not stationary (max |dq| = {max_speed:.4} rad/s)"
        )));
    }

    let index = joint_number - 1;
    let mut target = state.q;
    target[index] += delta;
    let min = FrankaEmika::JOINT_MIN[index];
    let max = FrankaEmika::JOINT_MAX[index];
    if !(min..=max).contains(&target[index]) {
        return Err(invalid(format!(
            "refusing to move: target {:.5} rad for joint {joint_number} is outside [{min}, {max}]",
            target[index]
        )));
    }

    println!(
        "planned nudge: joint {joint_number} {:.5} -> {:.5} rad ({:+.4} rad = {:+.2} deg), scale {scale}",
        state.q[index],
        target[index],
        delta,
        delta.to_degrees()
    );

    robot.set_default_behavior()?;
    robot.set_scale(scale)?;
    println!("starting blocking joint-position motion (robot will stop at the target)...");
    let started = std::time::Instant::now();
    match robot.move_to::<JointSpace<7>>(target) {
        Ok(()) => println!("move_to returned Ok after {:.3}s", started.elapsed().as_secs_f64()),
        Err(error) => {
            eprintln!(
                "move_to failed after {:.3}s: {error:?}",
                started.elapsed().as_secs_f64()
            );
            if let Ok(after_error) = read_state(&mut robot) {
                print_state(&after_error);
                println!("last_motion_errors: {:?}", after_error.last_motion_errors);
            }
            return Err(error);
        }
    }

    let after = read_state(&mut robot)?;
    print_state(&after);
    println!(
        "joint {joint_number} change: {:+.5} rad (requested {:+.5})",
        after.q[index] - state.q[index],
        delta
    );
    Ok(())
}
