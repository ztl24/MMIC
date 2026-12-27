//! Recovery runs outside control_with, before opening a fresh control session.
use super::*;
use franka_rust::types::{robot_error::ErrorFlag, robot_state::{RobotMode, RobotStateInter}};
use franka_rust::types::robot_types::SetCollisionBehaviorData;

const WAIT: &str = "正在自动清错，等待机械臂停稳并返回 Idle。";
const SETTLE: &str = "检测到 Cartesian Reflex。请松开全部输入，检查现场，等待停稳和接触解除。X 取消。";
const CONFIRM: &str = "已恢复 Idle。确认现场安全、夹爪空且张开后，松开全部输入，再按一下 Menu 接管（00 标准档）。X 退出。";
const TIMEOUT: Duration = Duration::from_secs(4);
const STILL: Duration = Duration::from_millis(300);

pub(super) enum Outcome {
    Start,
    Restart,
    Cancel,
    Unrelated,
}

#[derive(Debug, PartialEq)]
enum Action {
    Settle,
    Recover,
    Wait,
    Confirm,
    Ready,
    Cancel,
}

fn isolated_reflex(state: &RobotStateInter) -> bool {
    state.robot_mode == RobotMode::Reflux
        && state.reflex_reason == <[bool; 41]>::from(ErrorFlag::CARTESIAN_REFLEX)
}

// Contact is live. Cartesian collision flags can stay latched until the RPC.
// Also compare the estimates with the game's nominal contact thresholds.
fn unloaded(s: &RobotStateInter) -> bool {
    let limits = SetCollisionBehaviorData::default();
    s.joint_contact.into_iter().chain(s.cartesian_contact).all(|x| x == 0.)
        && s.tau_ext_hat_filtered.into_iter().zip(limits.lower_torque_thresholds_nominal)
            .chain(s.O_F_ext_hat_K.into_iter().zip(limits.lower_force_thresholds_nominal))
            .all(|(value, limit)| value.abs() < limit)
}

fn released_except_menu(p: PadControls) -> bool {
    p.lx.hypot(p.ly) <= STICK_DEADZONE && p.rx.hypot(p.ry) <= STICK_DEADZONE
        && p.lt < TRIGGER_RELEASE_THRESHOLD && p.rt < TRIGGER_RELEASE_THRESHOLD
        && !(p.lb || p.rb || p.dpup || p.dpdown || p.dpleft || p.dpright
            || p.a || p.b || p.x || p.y || p.back)
}

enum Collision {
    Settling { since: Instant, quiet: Option<Instant>, last: Instant },
    Requested(Instant),
    Idle { menu_armed: bool },
}

impl Collision {
    fn check(&mut self, s: &RobotStateInter, pad: PadControls, now: Instant) -> RobotResult<Action> {
        let mode = s.robot_mode;
        let cart = s.cartesian_collision;
        let joint = s.joint_collision;
        let other_fault = ErrorFlag::from(s.reflex_reason).bits() & !ErrorFlag::CARTESIAN_REFLEX.bits() != 0;
        if other_fault || joint.into_iter().any(|v| v != 0.) || cart.into_iter().any(|v| !v.is_finite())
            || !(isolated_reflex(s) || matches!(mode, RobotMode::Idle | RobotMode::AutomaticErrorRecovery))
        {
            return Err(invalid(format!("碰撞状态变化，请检查 Desk。{mode:?} joint={joint:?} cart={cart:?}")));
        }
        let neutral = released_except_menu(pad);
        let still = s.dq.into_iter().all(|v| v.abs() <= 0.005);
        match self {
            Self::Settling { since, quiet, last } => {
                if now.duration_since(*since) >= TIMEOUT || !isolated_reflex(s) {
                    return Err(invalid("无法确认连续停稳、接触解除和手柄回中，请检查 Desk。"));
                }
                if now.duration_since(*last) > Duration::from_millis(80) { *quiet = None; }
                *last = now;
                if !neutral || pad.start || !unloaded(s) || !still {
                    *quiet = None;
                    return Ok(Action::Settle);
                }
                if now.duration_since(*quiet.get_or_insert(now)) < STILL {
                    return Ok(Action::Settle);
                }
                *self = Self::Requested(now);
                Ok(Action::Recover)
            }
            Self::Requested(start) => {
                if now.duration_since(*start) >= TIMEOUT || !unloaded(s) {
                    return Err(invalid("恢复超时或仍有接触，请检查 Desk。"));
                }
                if mode != RobotMode::Idle || !still { return Ok(Action::Wait); }
                if cart.into_iter().any(|v| v != 0.) {
                    return Err(invalid("碰撞标志未清除，请检查 Desk。"));
                }
                *self = Self::Idle { menu_armed: false };
                Ok(Action::Confirm)
            }
            Self::Idle { menu_armed } => {
                if mode != RobotMode::Idle || cart.into_iter().any(|v| v != 0.) {
                    return Err(invalid(format!("等待 Menu 时机械臂退出 Idle 或再次报告碰撞，请检查 Desk。mode={mode:?} cartesian_collision={cart:?}")));
                }
                if !unloaded(s) {
                    let (jc, cc) = (s.joint_contact, s.cartesian_contact);
                    let (tau, force) = (s.tau_ext_hat_filtered, s.O_F_ext_hat_K);
                    return Err(invalid(format!("等待 Menu 时接触或外力检查未通过，请检查 Desk。joint_contact={jc:?} cartesian_contact={cc:?} tau_ext={tau:?} O_F_ext_hat_K={force:?}")));
                }
                if !still {
                    let dq = s.dq;
                    return Err(invalid(format!("等待 Menu 时关节速度超过停稳判据 0.005 rad/s，请检查 Desk。mode={mode:?} dq={dq:?}")));
                }
                if *menu_armed && neutral && pad.start { return Ok(Action::Ready); }
                *menu_armed = neutral && !pad.start;
                Ok(Action::Confirm)
            }
        }
    }
}

#[derive(Default)]
struct Startup {
    recovery_started: Option<Instant>,
    collision: Option<Collision>,
}

impl Startup {
    fn check(&mut self, state: &RobotStateInter, pad: PadControls, now: Instant) -> RobotResult<Action> {
        let mode = state.robot_mode;
        if pad.x || (pad.back && (mode != RobotMode::Idle || self.recovery_started.is_some() || self.collision.is_some())) {
            return Ok(Action::Cancel);
        }
        let dq = state.dq;
        let current = ErrorFlag::from(state.errors);
        // last_motion_errors only exposes one flag. Check the full stop reason.
        let reason = ErrorFlag::from(state.reflex_reason);
        if !current.is_empty() || dq.iter().any(|v| !v.is_finite() || v.abs() > 0.02) {
            return Err(invalid(format!("机械臂未就绪，请检查 Desk。{mode:?} current={current} dq={dq:?}")));
        }
        if self.recovery_started.is_none() && self.collision.is_none() && isolated_reflex(state) {
            self.collision = Some(Collision::Settling { since: now, quiet: None, last: now });
        }
        if let Some(collision) = &mut self.collision {
            return collision.check(state, pad, now);
        }
        if self.recovery_started.is_some_and(|t| now.duration_since(t) >= TIMEOUT) {
            return Err(invalid(format!("自动清错后仍未就绪，请检查 Desk。{mode:?} last={reason}")));
        }
        if mode == RobotMode::Idle {
            if state.joint_collision.into_iter().chain(state.cartesian_collision).any(|v| v != 0.) {
                return Err(invalid("Idle 仍有碰撞标志，请检查 Desk。"));
            }
            return Ok(Action::Ready);
        }
        if mode == RobotMode::AutomaticErrorRecovery {
            // Another client may already have requested recovery.
            self.recovery_started.get_or_insert(now);
            return Ok(Action::Wait);
        }

        // Never recover mixed collision faults via the generic control-error path.
        let safety = ErrorFlag::JOINT_POSITION_LIMITS_VIOLATION
            | ErrorFlag::CARTESIAN_POSITION_LIMITS_VIOLATION
            | ErrorFlag::SELFCOLLISION_AVOIDANCE_VIOLATION
            | ErrorFlag::JOINT_VELOCITY_VIOLATION
            | ErrorFlag::CARTESIAN_VELOCITY_VIOLATION
            | ErrorFlag::FORCE_CONTROL_SAFETY_VIOLATION
            | ErrorFlag::JOINT_REFLEX
            | ErrorFlag::CARTESIAN_REFLEX
            | ErrorFlag::CARTESIAN_VELOCITY_PROFILE_SAFETY_VIOLATION
            | ErrorFlag::POWER_LIMIT_VIOLATION
            | ErrorFlag::TAU_J_RANGE_VIOLATION
            | ErrorFlag::INSTABILITY_DETECTION
            | ErrorFlag::JOINT_MOVE_IN_WRONG_DIRECTION
            | ErrorFlag::BASE_ACCELERATION_INITIALIZATION_TIMEOUT
            | ErrorFlag::BASE_ACCELERATION_INVALID_READING;
        if mode != RobotMode::Reflux || reason.is_empty() || reason.bits() & safety.bits() != 0
            || state.joint_collision.into_iter().chain(state.cartesian_collision).any(|v| v != 0.)
        {
            return Err(invalid(format!("需人工检查 Desk。{mode:?} last={reason}")));
        }
        if self.recovery_started.is_some() { return Ok(Action::Wait); }
        self.recovery_started = Some(now);
        Ok(Action::Recover)
    }
}

pub(super) fn prepare(
    robot: &mut FrankaEmika, ui: &Monitor, xbox: &mut PadReader, quit: &AtomicBool,
    after_stop: bool,
) -> RobotResult<Outcome> {
    let mut startup = Startup::default();
    let mut notice = "";
    loop {
        // Only use the cached full packet after the SDK accepted a new state.
        robot.read_state().map_err(|e| invalid(format!("无法确认机械臂状态，请检查 Desk。{e:?}")))?;
        let state = *robot.robot_impl.robot_state.read().map_err(|_| invalid("无法读取机械臂状态"))?;
        let (pad, fresh) = xbox.poll_controls(PAD_STALE_MS);
        if quit.load(Ordering::Acquire) { return Ok(Outcome::Cancel); }
        if !fresh { return Err(invalid("手柄断开或输入过期，已取消启动。")); }
        if after_stop && startup.collision.is_none() && !isolated_reflex(&state) {
            return Ok(Outcome::Unrelated);
        }
        let action = startup.check(&state, pad, Instant::now())?;
        let message = match action {
            Action::Cancel => return Ok(Outcome::Cancel),
            Action::Ready => {
                if startup.collision.is_some() { return Ok(Outcome::Restart); }
                if startup.recovery_started.is_some() {
                    println!("机械臂已恢复 Idle。请松开手柄，等待夹爪就绪。");
                }
                return Ok(Outcome::Start);
            }
            Action::Settle => SETTLE,
            Action::Confirm => CONFIRM,
            Action::Wait | Action::Recover => WAIT,
        };
        if notice != message {
            notice = message;
            if action == Action::Settle {
                let (axes, force) = (state.cartesian_collision, state.O_F_ext_hat_K);
                println!("cartesian_collision={axes:?} O_F_ext_hat_K={force:?}");
            }
            if notice == CONFIRM {
                println!("{message}");
            } else {
                println!("mode={:?} last={}。{message}", state.robot_mode, ErrorFlag::from(state.reflex_reason));
            }
            ui.startup_message(message);
        }
        if action == Action::Recover {
            robot.automatic_error_recovery()
                .map_err(|e| invalid(format!("自动清错请求失败，请检查 Desk。{e:?}")))?;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn fault(reason: ErrorFlag) -> RobotStateInter {
        RobotStateInter { robot_mode: RobotMode::Reflux, reflex_reason: reason.into(), ..Default::default() }
    }

    fn collision() -> RobotStateInter {
        RobotStateInter {
            cartesian_collision: [1., 0., 0., 0., 0., 0.],
            ..fault(ErrorFlag::CARTESIAN_REFLEX)
        }
    }

    fn request_once(start: Instant) -> Startup {
        let mut s = Startup::default();
        for ms in (0..=300).step_by(20) {
            let action = s.check(&collision(), PadControls::default(), start + Duration::from_millis(ms)).unwrap();
            assert_eq!(action, if ms == 300 { Recover } else { Settle });
        }
        s
    }

    #[test]
    fn latched_cartesian_reflex_recovers_once_then_requires_a_fresh_menu_press() {
        let now = Instant::now();
        let mut s = request_once(now);
        let time = now + STILL;
        let pad = PadControls::default();
        let menu = PadControls { start: true, ..pad };
        let mut state = collision();
        assert_eq!(s.check(&state, pad, time).unwrap(), Wait);
        state.robot_mode = RobotMode::AutomaticErrorRecovery;
        assert_eq!(s.check(&state, menu, time).unwrap(), Wait);
        state.robot_mode = RobotMode::Idle;
        state.cartesian_collision = [0.; 6];
        for p in [menu, menu, pad, PadControls { lx: 0.5, ..menu }, menu, pad] {
            assert_eq!(s.check(&state, p, time).unwrap(), Confirm);
        }
        assert_eq!(s.check(&state, menu, time).unwrap(), Ready);
        assert_eq!(Startup::default().check(&state, pad, time).unwrap(), Ready);
    }

    #[test]
    fn contact_load_or_input_interrupts_the_entire_quiet_window() {
        let now = Instant::now();
        let pad = PadControls::default();
        for (state, p) in [
            (RobotStateInter { cartesian_contact: [1.; 6], ..collision() }, pad),
            (RobotStateInter { joint_contact: [1.; 7], ..collision() }, pad),
            (RobotStateInter { O_F_ext_hat_K: [-15.; 6], ..collision() }, pad),
            (RobotStateInter { tau_ext_hat_filtered: [f64::NAN; 7], ..collision() }, pad),
            (RobotStateInter { dq: [0.01; 7], ..collision() }, pad),
            (collision(), PadControls { lx: 0.3, ..pad }),
            (collision(), PadControls { start: true, ..pad }),
            (collision(), PadControls { rb: true, ..pad }),
        ] {
            let mut s = Startup::default();
            for ms in (0..=560).step_by(20) {
                let (sample, input) = if ms == 280 { (state, p) } else { (collision(), pad) };
                assert_eq!(s.check(&sample, input, now + Duration::from_millis(ms)).unwrap(), Settle);
            }
            assert!(s.check(&state, p, now + TIMEOUT).is_err());
        }
        let mut s = Startup::default();
        assert_eq!(s.check(&collision(), pad, now).unwrap(), Settle);
        assert_eq!(s.check(&collision(), pad, now + STILL).unwrap(), Settle);
    }

    #[test]
    fn waiting_for_menu_distinguishes_new_reflex_from_speed_or_load() {
        let now = Instant::now();
        let pad = PadControls::default();
        let idle = RobotStateInter { robot_mode: RobotMode::Idle, ..Default::default() };
        for (sample, detail) in [
            (RobotStateInter { cartesian_collision: [2., 0., 0., 0., 0., 0.], ..collision() }, "mode=Reflux"),
            (RobotStateInter { dq: [0.00917; 7], ..idle }, "dq="),
            (RobotStateInter { cartesian_contact: [1.; 6], ..idle }, "cartesian_contact="),
            (RobotStateInter { tau_ext_hat_filtered: [12.; 7], ..idle }, "tau_ext="),
        ] {
            let mut s = request_once(now);
            assert_eq!(s.check(&idle, pad, now + STILL).unwrap(), Confirm);
            let err = s.check(&sample, pad, now + STILL + Duration::from_millis(20)).unwrap_err();
            assert!(format!("{err:?}").contains(detail));
        }
    }

    #[test]
    fn collision_recovery_rejects_new_faults_timeout_or_latched_idle() {
        let now = Instant::now();
        let pad = PadControls::default();
        for state in [
            RobotStateInter { joint_collision: [1.; 7], ..collision() },
            RobotStateInter { cartesian_collision: [f64::NAN; 6], ..collision() },
            RobotStateInter { robot_mode: RobotMode::Idle, ..collision() },
            RobotStateInter { robot_mode: RobotMode::UserStopped, ..collision() },
            RobotStateInter { errors: ErrorFlag::CARTESIAN_REFLEX.into(), ..collision() },
            fault(ErrorFlag::JOINT_REFLEX | ErrorFlag::CARTESIAN_REFLEX),
        ] {
            assert!(Startup::default().check(&state, pad, now).is_err());
            assert!(request_once(now).check(&state, pad, now + STILL).is_err());
        }
        let mut s = request_once(now);
        assert!(s.check(&collision(), pad, now + STILL + TIMEOUT).is_err());
        let mut s = request_once(now);
        let idle = RobotStateInter { robot_mode: RobotMode::Idle, ..Default::default() };
        assert_eq!(s.check(&idle, pad, now + STILL).unwrap(), Confirm);
        assert!(s.check(&collision(), pad, now + STILL).is_err());
        let x = PadControls { x: true, ..pad };
        assert_eq!(request_once(now).check(&idle, x, now + STILL).unwrap(), Cancel);
    }

    #[test]
    fn automatically_recovers_once_then_requires_idle() {
        for reason in [
            ErrorFlag::CARTESIAN_MOTION_GENERATOR_JOINT_POSITION_LIMITS_VIOLATION,
            ErrorFlag::JOINT_MOTION_GENERATOR_POSITION_LIMITS_VIOLATION,
            ErrorFlag::CARTESIAN_MOTION_GENERATOR_ELBOW_LIMIT_VIOLATION,
            ErrorFlag::COMMUNICATION_CONSTRAINTS_VIOLATION,
            ErrorFlag::CARTESIAN_MOTION_GENERATOR_VELOCITY_DISCONTINUITY,
            ErrorFlag::COMMUNICATION_CONSTRAINTS_VIOLATION
                | ErrorFlag::CARTESIAN_MOTION_GENERATOR_JOINT_ACCELERATION_DISCONTINUITY,
        ] {
            let mut s = Startup::default();
            let now = Instant::now();
            let pad = PadControls::default();
            let mut state = fault(reason);
            assert_eq!(s.check(&state, pad, now).unwrap(), Recover);
            assert_eq!(s.check(&state, pad, now).unwrap(), Wait);
            state.robot_mode = RobotMode::AutomaticErrorRecovery;
            assert_eq!(s.check(&state, pad, now).unwrap(), Wait);
            state.robot_mode = RobotMode::Idle;
            assert_eq!(s.check(&state, pad, now).unwrap(), Ready);
            // An old motion error alone must never trigger a new request.
            assert_eq!(Startup::default().check(&state, pad, now).unwrap(), Ready);
        }
    }

    #[test]
    fn cancelled_busy_or_failed_startup_cannot_repeat_recovery() {
        let now = Instant::now();
        let pad = PadControls::default();
        let mut state = fault(ErrorFlag::COMMUNICATION_CONSTRAINTS_VIOLATION);
        let mut s = Startup::default();
        for p in [PadControls { x: true, ..pad }, PadControls { back: true, ..pad }] {
            assert_eq!(s.check(&state, p, now).unwrap(), Cancel);
        }
        assert_eq!(s.check(&state, pad, now).unwrap(), Recover);
        assert!(s.check(&state, pad, now + TIMEOUT).is_err());
        state.robot_mode = RobotMode::AutomaticErrorRecovery;
        let mut s = Startup::default();
        assert_eq!(s.check(&state, pad, now).unwrap(), Wait);
        state.robot_mode = RobotMode::Reflux;
        assert_eq!(s.check(&state, pad, now).unwrap(), Wait);
        assert!(s.check(&state, pad, now + TIMEOUT).is_err());
    }

    #[test]
    fn rejects_safety_faults_and_unverified_state() {
        let check = |state| Startup::default().check(&state, PadControls::default(), Instant::now());
        let comm = || fault(ErrorFlag::COMMUNICATION_CONSTRAINTS_VIOLATION);
        for mode in [RobotMode::UserStopped, RobotMode::Move, RobotMode::Guiding, RobotMode::Other] {
            assert!(check(RobotStateInter { robot_mode: mode, ..comm() }).is_err());
        }
        for reason in [
            ErrorFlag::empty(), ErrorFlag::JOINT_POSITION_LIMITS_VIOLATION,
            ErrorFlag::COMMUNICATION_CONSTRAINTS_VIOLATION | ErrorFlag::CARTESIAN_REFLEX,
            ErrorFlag::JOINT_MOTION_GENERATOR_POSITION_LIMITS_VIOLATION | ErrorFlag::JOINT_REFLEX,
        ] {
            assert!(check(fault(reason)).is_err());
        }
        assert!(check(RobotStateInter { joint_collision: [1.; 7], ..comm() }).is_err());
        let idle = RobotStateInter::default();
        assert!(check(RobotStateInter { errors: ErrorFlag::JOINT_REFLEX.into(), ..idle }).is_err());
        for speed in [0.03, f64::NAN] {
            assert!(check(RobotStateInter { dq: [speed; 7], ..idle }).is_err());
        }
    }
}
