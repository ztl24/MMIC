//! Terminal-only XY jogging in the base frame. No Z, rotation or hand commands.
use crate::console;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEventKind};
use franka_rust::FrankaEmika;
use robot_behavior::{Robot, RobotResult, behavior::*};

/// Commanded horizontal jog speed (m/s). Edit this constant to change it.
const MAX_SPEED_M_S: f64 = 0.1;
/// Command-shaping slew rate for the velocity ramp (m/s^2).
const MAX_ACCEL_M_S2: f64 = 0.15;

const KEY_W: u8 = 1 << 0;
const KEY_S: u8 = 1 << 1;
const KEY_A: u8 = 1 << 2;
const KEY_D: u8 = 1 << 3;

fn update_keys(mask: u8, event: Event) -> u8 {
    let key = match event {
        Event::FocusLost => return 0,
        Event::Key(key) => key,
        _ => return mask,
    };
    let bit = match key.code {
        KeyCode::Char('w' | 'W') => KEY_W,
        KeyCode::Char('s' | 'S') => KEY_S,
        KeyCode::Char('a' | 'A') => KEY_A,
        KeyCode::Char('d' | 'D') => KEY_D,
        _ => return mask,
    };
    match key.kind {
        KeyEventKind::Press | KeyEventKind::Repeat => mask | bit,
        KeyEventKind::Release => mask & !bit,
    }
}

fn jog(velocity: &mut [f64; 6], mask: u8, period: Duration, quit: bool) -> bool {
    let dt = if period.is_zero() {
        0.001
    } else {
        period.as_secs_f64().clamp(0.0005, 0.01)
    };
    let max_dv = MAX_ACCEL_M_S2 * dt;
    let held = |bit| f64::from(!quit && mask & bit != 0);
    let direction = [held(KEY_W) - held(KEY_S), held(KEY_A) - held(KEY_D)];
    for (v, d) in velocity[..2].iter_mut().zip(direction) {
        *v += (d * MAX_SPEED_M_S - *v).clamp(-max_dv, max_dv);
    }
    velocity[2..].fill(0.);
    let done = quit && velocity[0].hypot(velocity[1]) < 0.0005;
    if done { velocity.fill(0.); }
    done
}

pub fn run(ip: &str) -> RobotResult<()> {
    println!("scheduling: {}", console::boost_scheduling_priority());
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
    let raw_guard = console::RawModeGuard::new()?;
    let published = keys.clone();
    let mut mask = 0;
    let input_thread = console::spawn_listener(quit.clone(), move |event| {
        mask = update_keys(mask, event);
        published.store(mask, Ordering::Relaxed);
    });

    let mut velocity = [0.0_f64; 6];
    let mut max_speed_seen = 0.0_f64;

    #[cfg(feature = "fci-timing")]
    let mut trace = crate::timing::Trace::new(&robot);
    let outcome = robot.control_with::<CartesianVelocityControl<7>, _>(|_obs, period| {
        #[cfg(feature = "fci-timing")]
        let entered = std::time::Instant::now();
        let done = jog(
            &mut velocity,
            keys.load(Ordering::Relaxed),
            period,
            quit.load(Ordering::Relaxed),
        );
        max_speed_seen = max_speed_seen.max(velocity[0].hypot(velocity[1]));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyModifiers};

    #[test]
    fn held_keys_release_independently_and_clear_on_focus_loss() {
        let key = |c, kind| Event::Key(KeyEvent::new_with_kind(
            KeyCode::Char(c), KeyModifiers::NONE, kind,
        ));
        let w = update_keys(0, key('W', KeyEventKind::Press));
        assert_eq!(w, KEY_W);
        let wa = update_keys(w, key('a', KeyEventKind::Press));
        assert_eq!(update_keys(wa, key('a', KeyEventKind::Repeat)), KEY_W | KEY_A);
        assert_eq!(update_keys(wa, key('w', KeyEventKind::Release)), KEY_A);
        assert_eq!(update_keys(wa, Event::FocusLost), 0);
    }

    #[test]
    fn jog_is_xy_only_and_decelerates_on_release_or_quit() {
        let dt = Duration::from_millis(1);
        for (mask, xy) in [
            (KEY_W, [0.1, 0.]), (KEY_S, [-0.1, 0.]),
            (KEY_A, [0., 0.1]), (KEY_D, [0., -0.1]),
            (KEY_W | KEY_D, [0.1, -0.1]), (KEY_A | KEY_D, [0., 0.]),
        ] {
            let mut v = [0.; 6];
            for _ in 0..700 { assert!(!jog(&mut v, mask, dt, false)); }
            assert_eq!(v[..2], xy);
            assert_eq!(v[2..], [0.; 4]);
            let mut stopping = v;
            for _ in 0..700 { assert!(!jog(&mut v, 0, dt, false)); }
            assert_eq!(v, [0.; 6]);
            if xy != [0.; 2] { assert!(!jog(&mut stopping, mask, dt, true)); }
            assert!((0..700).any(|_| jog(&mut stopping, mask, dt, true)));
            assert_eq!(stopping, [0.; 6]);
        }
    }
}
