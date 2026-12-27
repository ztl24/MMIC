//! One manual game for keyboard simulation, Xbox simulation and live Xbox.
use super::*;
use crate::{console, invalid};
use state::Game;
use web::Monitor;

mod feel;
mod home;
mod startup;
mod state;
mod web;
#[cfg(test)]
mod tests;

pub(crate) fn run(ip: Option<&str>, keyboard: bool) -> RobotResult<()> {
    let kind = match (ip, keyboard) {
        (Some(_), false) => "live",
        (None, false) => "pad",
        (None, true) => "keyboard",
        (Some(_), true) => return Err(invalid("keyboard is offline only")),
    };
    let server = Monitor::serve(kind).map_err(|e| invalid(format!("无法在 127.0.0.1:7317 启动游戏面板: {e}")))?;
    run_game(ip, keyboard, &server.ui)
}

fn run_game(ip: Option<&str>, keyboard: bool, ui: &Monitor) -> RobotResult<()> {
    let quit = Arc::new(AtomicBool::new(false));
    let _console = (!keyboard).then(console::RawModeGuard::new).transpose()?;
    let _listener = (!keyboard).then(|| console::spawn_quit_listener(quit.clone())).transpose()?;
    let mut xbox = if keyboard { PadReader::default() } else { PadReader::start()? };
    if !keyboard {
        println!("Waiting for one Xbox pad. Release all inputs. Q / Esc to quit.");
        loop {
            let (pad, fresh) = xbox.poll_controls(PAD_STALE_MS);
            if quit.load(Ordering::Acquire) || pad.x { return Ok(()); }
            if let Some(e) = xbox.bridge_error() { return Err(invalid(e)); }
            if fresh { break; }
            thread::sleep(Duration::from_millis(20));
        }
    }
    let outcome = match ip {
        Some(ip) => live(ip, ui, &mut xbox, &quit),
        None => simulate(ui, &mut xbox, &quit, keyboard),
    };
    if let Some(e) = xbox.bridge_error() { eprintln!("Xbox: {e}"); }
    outcome
}

fn live(ip: &str, ui: &Monitor, xbox: &mut PadReader, quit: &AtomicBool) -> RobotResult<()> {
    println!("LIVE | No table/field limits. Horizontal modes may coast. RB brakes, X exits.");
    println!("Check open gripper, downward pose and workspace. {}", console::boost_scheduling_priority());
    let mut robot = FrankaEmika::new(ip);
    let first = startup::prepare(&mut robot, ui, xbox, quit, false)?;
    if matches!(first, startup::Outcome::Cancel) { return Ok(()); }
    robot.set_default_behavior()?;
    let (result, can_retry) = session(&mut robot, ip, ui, xbox, quit);
    // At most one collision recovery per invocation, including startup.
    if result.is_ok() { return result; }
    if !can_retry { return result; }
    if !matches!(first, startup::Outcome::Start) {
        eprintln!("本次启动已处理过碰撞，不再自动恢复。请检查现场和 Desk。");
        return result;
    }
    match startup::prepare(&mut robot, ui, xbox, quit, true)? {
        startup::Outcome::Restart => {
            let (second, _) = session(&mut robot, ip, ui, xbox, quit);
            if second.is_err() { eprintln!("接管后再次停机，不再自动恢复。请检查现场和 Desk。"); }
            second
        }
        startup::Outcome::Cancel => Ok(()),
        _ => result,
    }
}

// The observation precedes the outgoing command. The SDK may reject the
// faulting packet before the callback runs, so these are pre-stop samples.
#[derive(Clone, Copy)]
struct MotionSample {
    elapsed: f64,
    mode: u8,
    stick: [f64; 2],
    velocity: [f64; 3],
    wrench: Option<[f64; 6]>,
    period: Duration,
}

#[derive(Default)]
struct MotionTrace {
    start: Option<MotionSample>,
    last: Option<MotionSample>,
    peak_fx: Option<MotionSample>,
    active: bool,
}

impl MotionTrace {
    fn record(&mut self, f: &state::Frame, wrench: Option<[f64; 6]>, period: Duration) {
        let sample = MotionSample {
            elapsed: f.elapsed, mode: f.mode.id, stick: [f.pad.lx, f.pad.ly],
            velocity: [f.command[0], f.command[1], f.command[2]], wrench, period,
        };
        let active = f.requested != [0.; 2] && !f.braking && f.phase == state::Phase::Aim
            && f.preview.is_none() && f.pad.ry.abs() <= STICK_DEADZONE && f.hold == 0.;
        if active && !self.active {
            self.start = Some(sample);
            self.peak_fx = None;
        }
        self.active = active;
        if self.start.is_some() && let Some([fx, ..]) = wrench && fx.is_finite()
            && self.peak_fx.and_then(|p| p.wrench).is_none_or(|prev| fx.abs() > prev[0].abs())
        {
            self.peak_fx = Some(sample);
        }
        self.last = Some(sample);
    }

    fn report(&self) {
        if self.last.is_none() {
            eprintln!("没有收到有效控制帧。");
            return;
        }
        for (label, sample) in [("最近推杆首帧", self.start), ("此后 |Fx| 最大帧", self.peak_fx),
                                ("停机前最后有效帧", self.last)] {
            if let Some(s) = sample {
                eprintln!("{label} t={:.4}s dt={:?} mode={:02} LS={:.3?} cmd_xyz_mm_s={:.4?} O_F_ext_hat_K={:.3?}",
                    s.elapsed, s.period, s.mode, s.stick, s.velocity.map(|v| v * 1000.), s.wrench);
            }
        }
    }
}

fn session(robot: &mut FrankaEmika, ip: &str, ui: &Monitor, xbox: &mut PadReader,
           quit: &AtomicBool) -> (RobotResult<()>, bool) {
    // Never carry velocity, drift, pending commands or a hand worker across stops.
    let mut game = Game::default();
    let mut worker = match GripperWorker::start(ip) {
        Ok(worker) => worker,
        Err(error) => return (Err(error), false),
    };
    let grip = &worker.shared;
    let mut report_at = 0.;
    let mut final_frame = None;
    let mut trace = MotionTrace::default();
    let result = robot.control_with::<CartesianVelocityControl<7>, _>(|obs, period| {
        let (p, fresh) = xbox.poll_controls(PAD_STALE_MS);
        let pose = obs.flange.meas.pose.as_ref().map(|p| p.homo());
        let f = game.tick(p, fresh, pose, period, grip, quit.load(Ordering::Relaxed));
        trace.record(&f, obs.flange.meas.wrench, period);
        if f.done {
            final_frame = Some(f);
        } else if f.elapsed >= report_at {
            ui.publish(f);
            report_at = f.elapsed + 0.01;
        }
        (f.command, f.done)
    });
    if let Some(f) = final_frame { ui.publish_final(f); }
    let joined = worker.shutdown();
    if let Err(e) = &result {
        eprintln!("控制会话已停止。{e:?}");
        trace.report();
        match robot.read_state() {
            Ok(s) => eprintln!("robot_mode={:?} current_errors={:?} last_motion_errors={:?} cartesian_collision={:?}",
                s.robot_mode, s.current_errors, s.last_motion_errors, s.cartesian_collision),
            Err(read_error) => {
                eprintln!("停机后读取机械臂状态失败，未请求自动恢复，请检查 Desk。{read_error:?}");
                return (result, false);
            }
        }
        if !joined {
            eprintln!("无法确认夹爪线程已正常结束，不自动恢复。请检查现场和 Desk。");
        } else if !game.hand_clear_for_restart() {
            eprintln!("无法确认会话处于空爪手动阶段，不自动恢复。请检查现场和 Desk。");
        }
    } else {
        println!("Game finished: {}", game.reason);
    }
    (result, joined && game.hand_clear_for_restart())
}

// Lives outside the simulated round, so keeping View down across a restart
// cannot retrigger it. A monotonic clock measures human time, not physics ticks.
#[derive(Default)]
struct ViewHold {
    since: Option<Instant>,
    held_ms: u16,
    generation: u32,
}

impl ViewHold {
    const RESET_MS: u16 = 2000;

    fn update(&mut self, down: bool, now: Instant) -> bool {
        if !down {
            self.since = None;
            self.held_ms = 0;
            return false;
        }
        if self.held_ms == Self::RESET_MS { return false; }
        let start = *self.since.get_or_insert(now);
        self.held_ms = (now - start).as_millis().min(Self::RESET_MS as u128) as u16;
        if self.held_ms < Self::RESET_MS { return false; }
        self.generation = self.generation.wrapping_add(1);
        true
    }
}

// A new round discards the simulated hand acknowledgements, motion model,
// commands and pose together. Only the offline loop owns this object.
struct DemoRound {
    game: Game,
    grip: GripperShared,
    pose: [f64; 16],
    angle: f64,
    close_time: f64,
    open_time: f64,
    open_id: u32,
}

impl DemoRound {
    const DT: Duration = Duration::from_millis(1);

    fn new() -> Self {
        let grip = GripperShared::default();
        grip.status.store(GRIPPER_READY, Ordering::Release);
        Self {
            game: Game::default(),
            grip,
            pose: [1.,0.,0.,0., 0.,-1.,0.,0., 0.,0.,-1.,0., 0.,0.,0.,1.],
            angle: 0.,
            close_time: 0.,
            open_time: 0.,
            open_id: 0,
        }
    }

    fn tick(&mut self, p: PadControls, fresh: bool, quit: bool,
            mut view: Option<&mut ViewHold>, now: Instant) -> state::Frame {
        if let Some(hold) = view.as_deref_mut() {
            let active = fresh && !quit && !p.x && self.game.reason.is_empty();
            if hold.update(active && p.back, now) {
                *self = Self::new();
            }
        }
        // Forward View unchanged for normal preview cancellation. A fresh
        // game waits for neutral inputs, including View, before accepting motion.
        let mut frame = self.game.tick(p, fresh, Some(self.pose), Self::DT, &self.grip, quit);
        frame.demo_reset = view.map(|h| state::DemoReset {
            generation: h.generation,
            held_ms: h.held_ms,
        });

        let grip = &self.grip;
        let dt = Self::DT.as_secs_f64();
        let seq = grip.close_request.load(Ordering::Relaxed);
        if seq != grip.close_completed.load(Ordering::Relaxed) {
            self.close_time += dt;
            if self.close_time >= 0.55 {
                self.close_time = 0.;
                grip.close_result.store(GRIPPER_RESULT_OK, Ordering::Relaxed);
                grip.close_completed.store(seq, Ordering::Release);
            }
        }
        let open_id = grip.open_requested.load(Ordering::Acquire);
        if self.open_id != open_id {
            self.open_time = 0.;
            self.open_id = open_id;
        }
        if open_id != 0 && grip.open_completed.load(Ordering::Acquire) != open_id {
            self.open_time += dt;
            if self.open_time >= 0.55 {
                grip.open_completed.store(open_id, Ordering::Release);
            }
        }
        for i in 0..3 { self.pose[12 + i] += frame.command[i] * dt; }
        self.angle += frame.command[5] * dt;
        self.pose[0] = self.angle.cos();
        self.pose[1] = self.angle.sin();
        self.pose[4] = self.angle.sin();
        self.pose[5] = -self.angle.cos();
        frame
    }
}

fn simulate(ui: &Monitor, xbox: &mut PadReader,
            quit: &AtomicBool, keyboard: bool) -> RobotResult<()> {
    let mut round = DemoRound::new();
    let mut view = (!keyboard).then(ViewHold::default);
    let mut next = Instant::now();
    loop {
        let (p, fresh) = if keyboard {
            (ui.demo_keys(), true)
        } else {
            xbox.poll_controls(PAD_STALE_MS)
        };
        let f = round.tick(p, fresh, quit.load(Ordering::Acquire), view.as_mut(), Instant::now());
        if f.done {
            ui.publish_final(f);
            println!("Demo ended: {}", f.reason);
            return Ok(());
        }
        ui.publish(f);
        next += DemoRound::DT;
        let now = Instant::now();
        if next > now {
            thread::sleep(next - now);
        } else if now - next > Duration::from_millis(25) { next = now; }
    }
}
