use super::{
    feel::{Choice, Feel},
    state::{Phase, Frame},
    *,
};
const T: Duration = Duration::from_millis(1);
fn bare() -> PadControls { PadControls::default() }

#[test]
fn view_requires_two_uninterrupted_seconds_and_release_before_reuse() {
    let t = Instant::now();
    let mut hold = ViewHold::default();
    assert!(!hold.update(true, t));
    assert!(!hold.update(true, t + 1999 * T));
    assert!(!hold.update(false, t + 2000 * T));
    assert!(!hold.update(true, t + 2100 * T));
    assert!(!hold.update(true, t + 4099 * T));
    assert!(hold.update(true, t + 4100 * T));
    assert!(!hold.update(true, t + 9000 * T));
    assert_eq!(hold.generation, 1);
    assert!(!hold.update(false, t + 9010 * T));
    assert!(!hold.update(true, t + 9020 * T));
    assert!(hold.update(true, t + 11020 * T));
    assert_eq!(hold.generation, 2);
}

#[test]
fn pad_demo_reset_while_carrying_restores_a_new_round_only_once() {
    let mut round = DemoRound::new();
    let mut view = ViewHold::default();
    let mut now = Instant::now();
    let mut go = |p: PadControls, ms: u32| {
        let mut frame = None;
        for _ in 0..ms {
            frame = Some(round.tick(p, true, false, Some(&mut view), now));
            now += T;
        }
        frame.unwrap()
    };
    let right = PadControls { dpright: true, ..bare() };
    let back = PadControls { back: true, ..bare() };
    go(bare(), 200);
    go(right, 40);
    go(PadControls { start: true, ..bare() }, 40);
    go(bare(), 200);
    go(right, 40);
    let cancel = go(back, 120);
    assert!(cancel.preview.is_none());
    assert_eq!(cancel.mode.id, 1);
    go(bare(), 250);
    go(PadControls { ly: -1., rt: 1., ..bare() }, 500);
    assert!(go(bare(), 4000).ready);
    go(PadControls { b: true, ..bare() }, 700);
    assert!(go(bare(), 1000).carrying);
    let before = go(back, 2000);
    assert!(before.carrying && before.pos[0] > 0.001 && before.angle.abs() > 0.001);
    assert_eq!(before.demo_reset.unwrap().held_ms, 1999);
    let f = go(back, 1);
    assert_eq!(f.demo_reset.unwrap().generation, 1);
    assert_eq!(f.mode, Choice::default());
    assert_eq!(f.phase, Phase::Aim);
    assert!(!f.carrying && !f.ready && f.preview.is_none());
    assert_eq!(f.pos, [0.; 3]);
    assert_eq!(f.angle, 0.);
    assert_eq!(f.command, [0.; 6]);
    assert_eq!(f.deliveries, 0);
    let held = go(PadControls { lx: 1., ..back }, 2500);
    assert_eq!(held.demo_reset.unwrap().generation, 1);
    assert!(held.elapsed > 2.4 && !held.ready);
    assert_eq!(held.pos, [0.; 3]);
    assert!(go(bare(), 200).ready);
    assert!(go(PadControls { lx: 1., ..bare() }, 500).pos[1] < 0.);
}

#[test]
fn long_view_does_not_reset_shared_controller_or_keyboard_demo() {
    let mut r = Rig::new();
    r.choose(3);
    r.go(PadControls { ry: 1., ..bare() }, 600);
    let z = r.go(bare(), 1000).pos[2];
    let back = PadControls { back: true, ..bare() };
    let f = r.go(back, 3000);
    assert_eq!(f.phase, Phase::Aim);
    assert_eq!(f.mode.id, 3);
    assert_eq!(f.pos[2], z);
    assert!(serde_json::to_value(f).unwrap().get("demo_reset").is_none());
    let mut round = DemoRound::new();
    let t = Instant::now();
    for i in 0..3000 {
        let f = round.tick(back, true, false, None, t + T * i);
        assert!(f.demo_reset.is_none());
    }
}

#[test]
fn quit_disconnect_and_x_take_priority_over_view_reset() {
    for (fresh, quit, x) in [(false, false, false), (true, true, false), (true, false, true)] {
        let mut round = DemoRound::new();
        let mut hold = ViewHold::default();
        let t = Instant::now();
        let down = PadControls { back: true, ..bare() };
        round.tick(down, true, false, Some(&mut hold), t);
        let f = round.tick(PadControls { x, ..down }, fresh, quit, Some(&mut hold), t + 2000 * T);
        assert_eq!(f.phase, Phase::Stop);
        assert_eq!(hold.generation, 0);
    }
}

#[test]
fn button_round_trip() {
    let shared = XboxShared::default();
    for bit in 3..=10 {
        let mut p = PadSnapshot { connected: true, ..Default::default() };
        match bit {
            3 => p.lb = true,
            4 => p.rb = true,
            5 => p.dpup = true,
            6 => p.dpdown = true,
            7 => p.dpleft = true,
            8 => p.dpright = true,
            9 => p.start = true,
            _ => p.back = true,
        }
        shared.publish(p, now_ms());
        let (q, ok) = shared.poll_controls(PAD_STALE_MS);
        assert!(ok);
        let btn =
            [q.lb, q.rb, q.dpup, q.dpdown, q.dpleft, q.dpright, q.start,
                    q.back];
        assert_eq!(btn.iter().position(|x|*x),Some(bit-3));
        assert_eq!(btn.iter().filter(|x|**x).count(),1);
    }
}

#[test]
fn ice_and_space_have_different_release_dynamics() {
    for id in [1, 3] {
        let m = Choice { id };
        let mut f = Feel::default();
        let mut speed = 0.;
        for _ in 0..1000 { speed = f.tick(m, [0.5, 0.], [0.; 2], 0.001)[0]; }
        let mut end = 0.;
        for _ in 0..500 { end = f.tick(m, [0., 0.], [0.; 2], 0.001)[0]; }
        let ratio = if id == 1 { (-1_f64).exp() } else { 1. };
        assert!((end/speed-ratio).abs()<0.002);
        for _ in 0..5000 { f.tick(m, [0., 0.], [0.; 2], 0.001); }
        assert!(f.quiet());
    }
}

#[test]
fn second_order_peak_rise_and_resonance() {
    fn response(id: u8, sine: bool) -> (f64, f64) {
        let mut feel = Feel::default();
        let mode = Choice { id };
        let input = 0.009 / mode.speed_limit(); // Same 9 mm/s stimulus across speed limits.
        let mut peak = 0f64;
        let mut early = 0.;
        for n in 0..8000 {
            let amp = if sine { (n as f64 * 0.008).sin() } else { 1. };
            let v = feel.tick(mode, [amp * input, 0.], [0.; 2], 0.001)[0];
            if !sine || n > 3000 { peak = peak.max(v); }
            if n == 400 { early = v; }
        }
        (peak, early)
    }
    assert!((0.012..0.013).contains(&response(2, false).0));
    assert!((0.004..0.006).contains(&response(5, false).1));
    assert!((0.021..0.024).contains(&response(6, true).0));
}

#[test]
fn variable_dt_delay_preserves_impulse_area() {
    let mut f = Feel::default();
    let mode = Choice { id: 4 };
    let mut input_area = 0.;
    let mut time = 0.;
    let mut area = 0.;
    for k in 0..2000 {
        let dt = [0.0005, 0.001, 0.002, 0.004][k % 4];
        let sign = if time < 0.10 { 1. } else { 0. };
        input_area += sign * dt * mode.speed_limit();
        let v = f.tick(mode, [sign, 0.], [0.; 2], dt);
        time += dt;
        if time <= 0.299 { assert_eq!(v,[0.;2]); assert!(!f.quiet()); }
        area += dt * v[0];
    }
    assert!((area - input_area).abs() < 1e-10);
    assert!(f.quiet());
}

struct Rig {
    game: Game,
    grip: GripperShared,
    pose: [f64; 16],
}

impl Rig {
    fn new() -> Self {
        let mut r =
            Rig {
                game: Game::default(),
                grip: GripperShared::default(),
                pose: [1., 0., 0., 0., 0., -1., 0., 0., 0., 0., -1., 0., 0.,
                        0., 0., 1.],
            };
        r.grip.status.store(GRIPPER_READY, Ordering::Release);
        r.pose[12..15].copy_from_slice(&[0.45, -0.15, 0.33]);
        let f = r.go(bare(), 250);
        assert!(f.ready && f.phase == Phase::Aim);
        assert_eq!(f.pos, [0.; 3]);
        r
    }

    fn go(&mut self, p: PadControls, ms: usize) -> Frame {
        let mut last = None;
        for _ in 0..ms {
            let f =
                self.game.tick(p, true, Some(self.pose), T, &self.grip,
                    false);
            for j in 0..3 { self.pose[12 + j] += f.command[j] * 0.001; }
            last = Some(f);
        }
        last.unwrap()
    }

    fn choose(&mut self, id: u8) -> Frame {
        for _ in 0..id {
            self.go(PadControls { dpright: true, ..bare() }, 60);
            self.go(bare(), 20);
        }
        self.go(PadControls { start: true, ..bare() }, 20);
        self.go(bare(), 220)
    }
}

#[test]
fn standard_stick_start_and_pre_stop_trace() {
    let mut r = Rig::new();
    let mut trace = MotionTrace::default();
    let sample = |fx| Some([fx, 0., 0., 0., 0., 0.]);
    trace.record(&r.go(bare(), 1), sample(6.), T);
    assert!(trace.start.is_none());
    for ly in [-1., 1.] {
        let push = PadControls { ly, ..bare() };
        let initial = r.go(push, 1);
        trace.record(&initial, sample(4.6), T);
        assert_eq!(initial.mode, Choice::default());
        assert!((initial.command[0] + ly * 1.2e-6).abs() < 1e-12);
        assert_eq!(initial.command[1..], [0.; 5]);
        assert_eq!(trace.start.unwrap().elapsed, initial.elapsed);
        assert_eq!(trace.peak_fx.unwrap().wrench, sample(4.6));
        let mut v = initial.command[0];
        for i in 2..=100 {
            let f = r.go(push, 1);
            assert!(-ly * f.command[0] > -ly * v);
            v = f.command[0];
            trace.record(&f, sample(if i == 50 { -7. } else { 5. }), T);
            if [10, 50, 100].contains(&i) {
                println!("mode=00 LY={ly} t={i}ms X={:.4} mm/s", v * 1000.);
            }
        }
        assert_eq!(trace.peak_fx.unwrap().wrench, sample(-7.));
        assert_eq!(trace.last.unwrap().velocity, [v, 0., 0.]);
        trace.report();
        trace.record(&r.go(bare(), 1000), None, T);
        assert!(!trace.active);
    }
}

#[test]
fn fresh_session_does_not_replay_space_drift_or_held_inputs() {
    let mut r = Rig::new();
    r.choose(3);
    let push = PadControls { ly: -1., ..bare() };
    r.go(push, 1000);
    assert!(r.go(bare(), 300).command[0] > 0.005);
    assert!(r.game.hand_clear_for_restart());
    r.game = Game::default();
    assert!(!r.game.hand_clear_for_restart());
    let pos = r.pose;
    assert_eq!(r.go(push, 500).command, [0.; 6]);
    let f = r.go(bare(), 1600);
    assert!(f.ready && f.mode.id == 0);
    assert_eq!(r.pose, pos);
    r.go(PadControls { b: true, ..bare() }, 100);
    assert!(!r.game.hand_clear_for_restart());
    r.go(PadControls { b: true, ..bare() }, 500);
    assert!(!r.game.hand_clear_for_restart());
}

#[test]
fn easing_stick_mid_ramp_keeps_command_jerk_bounded() {
    // Keep the 30 -> 10 mm/s case that previously snapped acceleration to zero.
    // Measure the command stream independently of the tracker's stored state.
    let mut r = Rig::new();
    let dt = T.as_secs_f64();
    let (mut v, mut a, mut peak) = (0., 0., 0_f64);
    for (speed, ticks) in [(0.030, 150), (0.010, 900), (0., 900)] {
        let ly = if speed == 0. { 0. } else {
            -STICK_DEADZONE - (1. - STICK_DEADZONE) * speed / MAX_LINEAR_SPEED_M_S
        };
        for _ in 0..ticks {
            let next = r.go(PadControls { ly, ..bare() }, 1).command[0];
            let next_a = (next - v) / dt;
            peak = peak.max((next_a - a).abs() / dt);
            (v, a) = (next, next_a);
        }
        if ticks == 900 { assert!((v - speed).abs() < 1e-12); }
    }
    println!("Peak X command jerk: {peak:.6} m/s^3");
    assert!(peak <= MAX_LINEAR_ACCEL_M_S2 * JERK_FACTOR + 1e-8);
}

#[test]
fn all_modes_slew_each_command_axis_through_reversals_braking_and_exit() {
    let forward = PadControls { ly: -1., lx: -0.5, rt: 1., ..bare() };
    let reverse = PadControls { ly: 1., lx: 0.5, lt: 1., ..bare() };
    for id in 0..=6 {
        let mut r = Rig::new();
        // A tilted tool makes a trigger affect all three angular components.
        r.pose[..12].copy_from_slice(&[
            0.8, 0.6, 0., 0., 0.48, -0.64, 0.6, 0., 0.36, -0.48, -0.8, 0.,
        ]);
        r.go(bare(), 250);
        r.choose(id);
        assert_eq!(r.go(bare(), 200).mode, Choice { id });
        let mut v = [0.; 6];
        let mut a = [0.; 6];
        let mut moved = [false; 6];
        let mut done = false;
        for i in 0..5200 {
            let p = match i {
                0..600 => forward,
                600..1040 => reverse,
                1040..1190 => PadControls { lb: true, ..forward },
                1190..1370 => PadControls { ry: 1., ..bare() },
                1370..1510 => PadControls { ry: -1., ..bare() },
                1510..1540 => PadControls { rb: true, ..bare() },
                1540..3200 => bare(),
                3200..3700 => forward,
                _ => PadControls { x: true, ..bare() },
            };
            let period = match i % 157 {
                30 => Duration::from_micros(500),
                31 => 5 * T,
                _ => T,
            };
            let dt = period.as_secs_f64();
            let f = r.game.tick(p, true, Some(r.pose), period, &r.grip, false);
            for axis in 0..6 {
                let (max_v, max_a) = if axis < 3 {
                    (if axis == 2 { MAX_VERTICAL_SPEED_M_S } else { f.mode.speed_limit() }, MAX_LINEAR_ACCEL_M_S2)
                } else {
                    (MAX_ANGULAR_SPEED_DEG_S.to_radians(), MAX_ANGULAR_ACCEL_DEG_S2.to_radians())
                };
                let next_a = (f.command[axis] - v[axis]) / dt;
                let jerk = (next_a - a[axis]) / dt;
                assert!(f.command[axis].abs() <= max_v + 1e-12);
                assert!(next_a.abs() <= max_a + 1e-10);
                assert!(jerk.abs() <= max_a * JERK_FACTOR + 1e-8,
                    "mode {id}, tick {i}, axis {axis}, jerk {jerk}");
                moved[axis] |= f.command[axis] != 0.;
                a[axis] = next_a;
            }
            v = f.command;
            if i == 3199 { assert!(f.ready && v == [0.; 6]); }
            if i == 3699 { assert_ne!(v, [0.; 6]); }
            if f.done {
                assert!(i > 3700);
                assert_eq!(v, [0.; 6]);
                assert_eq!(a, [0.; 6]);
                done = true;
                break;
            }
        }
        assert!(done && moved.iter().all(|&m| m));
    }
}

#[test]
fn horizontal_speed_limit_holds_at_full_stick_and_through_turns() {
    for id in 0..=6 {
        let mut r = Rig::new();
        let limit = if id == 0 { 0.030 } else { 0.060 };
        assert_eq!(r.choose(id).horizontal_limit_mm_s, limit * 1000.);
        for (lx, ly) in [(0., -1.), (-1., -1.), (-1., 0.), (1., 1.)] {
            let mut speed = 0.;
            // Space retains its 12 mm/s² thrust and needs longer to turn at full speed.
            let ticks = if id == 3 { 20000 } else { 12000 };
            for _ in 0..ticks {
                let f = r.go(PadControls { lx, ly, ..bare() }, 1);
                speed = f.command[0].hypot(f.command[1]);
                assert!(speed <= limit + 1e-12, "mode {id}, speed {speed}");
            }
            assert!((speed - limit).abs() < 0.00001, "mode {id}, speed {speed}");
        }
        let lift = r.go(PadControls { ry: -1., ..bare() }, 1500);
        assert_eq!(lift.command[2], 0.030);
    }
}

#[test]
fn manual_all_modes_allow_vertical_jog_without_alignment_or_return() {
    for id in 0..=6 {
        let mut r = Rig::new();
        assert_eq!(r.choose(id).mode.id, id);
        let xy = r.go(PadControls { ly: -1., ..bare() }, 1200);
        assert!(xy.pos[0] > 0.001);
        let low = r.go(PadControls { ry: 1., ..bare() }, 3500);
        assert!(low.pos[2] < -0.07 && low.phase == Phase::Aim);
        assert_eq!(low.queued, [0.; 2]);
        let rest = r.go(bare(), 1100);
        assert_eq!(rest.command, [0.; 6]);
        let high = r.go(PadControls { ry: -1., ..bare() }, 4800);
        assert!(high.pos[2] > 0.01 && high.mode.id == id);
    }
    let mut r = Rig::new();
    let f = r.go(PadControls { ly: -1., ..bare() }, 6000);
    assert!(f.pos[0] > 0.15); // Beyond the initial plot window.
}

#[test]
fn manual_hand_never_moves_the_arm_or_repeats_on_hold() {
    let mut r = Rig::new();
    let close = PadControls { b: true, ..bare() };
    let open = PadControls { y: true, ..bare() };
    assert_eq!(r.go(close, 400).phase, Phase::Aim);
    assert_eq!(r.go(close, 180).phase, Phase::Closing);
    r.grip.close_result.store(GRIPPER_RESULT_OK, Ordering::Relaxed);
    r.grip.close_completed.store(1, Ordering::Release);
    assert_eq!(r.go(close, 1200).phase, Phase::Aim);
    assert_eq!(r.grip.close_request.load(Ordering::Acquire), 1);
    assert_eq!(r.go(bare(), 1000).pos, [0.; 3]);
    assert_eq!(r.go(open, 600).phase, Phase::Opening);
    assert!(r.grip.open_requested.load(Ordering::Acquire));
    r.go(bare(), 250);
    assert!(!r.grip.open_requested.load(Ordering::Acquire));
    assert_eq!(r.go(open, 600).phase, Phase::Opening);
    r.grip.open_completed.store(1, Ordering::Release);
    let f = r.go(bare(), 500);
    assert_eq!(f.deliveries, 1);
    assert_eq!(f.pos, [0.; 3]);
    assert!(!f.carrying && f.ready);
}

#[test]
fn unconfirmed_grasp_keeps_game_ready_for_open_and_retry() {
    let mut r = Rig::new();
    r.choose(4);
    let close = PadControls { b: true, ..bare() };
    let open = PadControls { y: true, ..bare() };
    assert_eq!(r.go(close, 600).phase, Phase::Closing);
    r.grip.finish_close(1, Ok(false));
    let f = r.go(close, 1200);
    assert!(f.grasp_unconfirmed && !f.carrying && !f.done && f.braking);
    assert_eq!(f.phase, Phase::Aim);
    assert_eq!(f.mode.id, 4);
    assert_eq!(r.grip.status.load(Ordering::Acquire), GRIPPER_READY);
    assert_eq!(r.grip.close_request.load(Ordering::Acquire), 1);
    assert!(!r.grip.stop_requested.load(Ordering::Acquire));
    assert_eq!(r.go(PadControls { ry: -1., ..bare() }, 500).command, [0.; 6]);
    assert!(r.go(bare(), 250).ready);
    assert_eq!(r.go(open, 600).phase, Phase::Opening);
    r.grip.open_completed.store(1, Ordering::Release);
    assert!(!r.go(bare(), 300).grasp_unconfirmed);
    assert_eq!(r.go(close, 600).phase, Phase::Closing);
    r.grip.finish_close(2, Ok(true));
    let f = r.go(bare(), 300);
    assert!(f.ready && f.carrying && !f.grasp_unconfirmed);
    assert_eq!(f.pos, [0.; 3]);
}

#[test]
fn gripper_io_error_still_stops_the_game() {
    let mut r = Rig::new();
    r.go(PadControls { b: true, ..bare() }, 600);
    r.grip.finish_close(1, Err(std::io::ErrorKind::UnexpectedEof.into()));
    let f = r.go(bare(), 1);
    assert!(f.done && !f.carrying && !f.grasp_unconfirmed);
    assert_eq!(f.phase, Phase::Stop);
    assert!(r.grip.stop_requested.load(Ordering::Acquire));
}

#[test]
fn manual_requires_neutral_and_rejects_conflicts_and_stale_input() {
    let mut r = Rig::new();
    r.game = Game::default();
    let down = PadControls { ry: 1., ..bare() };
    assert_eq!(r.go(down, 500).command, [0.; 6]);
    r.go(bare(), 200);
    assert_eq!(r.go(PadControls { a: true, ..bare() }, 500).command, [0.; 6]);
    r.go(bare(), 200);
    r.go(PadControls { b: true, y: true, ..bare() }, 700);
    r.go(bare(), 200);
    r.go(down, 600);
    r.go(PadControls { b: true, ..bare() }, 1200);
    assert_eq!(r.grip.close_request.load(Ordering::Acquire), 0);
    assert!(!r.grip.open_requested.load(Ordering::Acquire));
    r.go(bare(), 200);
    r.go(down, 500);
    r.go(PadControls { rb:true, ..down }, 10);
    assert_eq!(r.go(down, 1000).command, [0.; 6]);
    r.go(bare(), 300);
    r.go(down, 600);
    let f = r.game.tick(down, false, Some(r.pose), T, &r.grip, false);
    assert_eq!(f.phase, Phase::Stop);
    assert!(r.go(down, 1000).done);
    assert!(r.grip.stop_requested.load(Ordering::Acquire));
}

#[test]
fn preview_cancel_commit_and_ignore_vertical_dpad() {
    let mut r = Rig::new();
    for p in [PadControls { dpup: true, ..bare() }, PadControls { dpdown: true, ..bare() }] {
        assert!(r.go(p, 50).preview.is_none());
    }
    let f = r.go(PadControls { dpleft: true, ..bare() }, 1200);
    assert_eq!(f.mode.id,0);
    assert_eq!(f.preview.unwrap().id,6);
    r.go(PadControls { back: true, ..bare() }, 10);
    assert_eq!(r.go(bare(),130).mode.id,0);
    r.go(PadControls { dpright: true, ..bare() }, 50);
    r.go(PadControls { dpup: true, ..bare() }, 50);
    r.go(PadControls { start: true, ..bare() }, 50);
    assert_eq!(r.go(bare(), 200).mode, Choice { id: 1 });
}

#[test]
fn lag_rejects_early_a_and_rb_purges_queue() {
    let mut r = Rig::new();
    assert_eq!(r.choose(4).mode.id,4);
    r.go(PadControls { ly: -1., ..bare() }, 100);
    assert_eq!(r.go(PadControls{a:true,..bare()},30).phase,Phase::Aim);
    r.go(PadControls { rb: true, ..bare() }, 5);
    let f = r.go(bare(), 1500);
    assert_eq!(f.phase,Phase::Aim);
    assert_eq!(f.pos,[0.;3]);
}

#[test]
fn spring_release_follows_outgoing_speed_even_after_countersteering() {
    let push = PadControls { ly: -1., ..bare() };
    let mut backswings = Vec::new();
    for ms in [120, 280, 500, 1200] {
        let mut r = Rig::new();
        r.choose(2);
        let v = r.go(push, ms).command[0];
        let start = r.pose[12];
        let mut high = start;
        let mut back: f64 = 0.;
        let mut first = 0.;
        for i in 0..1800 {
            let f = r.go(bare(), 1);
            if i == 0 { first = f.target[0]; }
            high = high.max(r.pose[12]);
            back = back.max(high - r.pose[12]);
        }
        println!("hold={ms} ms outgoing={:.2} first_target={:.2} mm/s back={:.2} mm",
            1000. * v, 1000. * first, 1000. * back);
        backswings.push((v, first, back));
    }

    // At the velocity zero crossing there may still be acceleration. Compare
    // against RB, which clears the spring but keeps the same jerk limits.
    let residual = |brake| {
        let mut r = Rig::new();
        r.choose(2);
        assert!(r.go(push, 500).command[0] > 0.030);
        let reverse = PadControls { ly: 1., ..bare() };
        let stopped = (0..800).map(|_| r.go(reverse, 1))
            .find(|f| f.command[0].abs() < 0.0001).expect("countersteer did not stop");
        let mut travel = 0.;
        for i in 0..4500 {
            let f = r.go(PadControls { rb: brake && i == 0, ..bare() }, 1);
            travel += f.command[0].abs() * 0.001;
        }
        assert!(r.go(bare(), 1).ready);
        println!("countersteer rb={brake} outgoing={:.3} mm/s residual travel={:.3} mm",
            stopped.command[0] * 1000., travel * 1000.);
        travel
    };
    let released = residual(false);
    let braked = residual(true);
    assert!(released < 0.0016 && (released - braked).abs() < 0.00005);
    for (v, first, _) in &backswings {
        assert!((first - v).abs() < 0.0001);
    }
    assert!(backswings.windows(2).all(|w| w[0].2 < w[1].2));
    assert!(backswings[0].2 < 0.001 && backswings[3].2 > 0.009);
}

#[test]
fn spring_release_after_gradual_centering_has_small_travel() {
    let mut r = Rig::new();
    let limit = r.choose(2).horizontal_limit_mm_s;
    r.go(PadControls { lx: 1., ..bare() }, 500);
    // Reduce the requested speed by 20 mm/s each second.
    let ramp_ms = (limit / 20. * 1000.).round() as usize;
    for i in (1..=ramp_ms).rev() {
        let lx = STICK_DEADZONE + (1. - STICK_DEADZONE) * i as f64 / ramp_ms as f64;
        r.go(PadControls { lx, ..bare() }, 1);
    }
    let origin = r.pose[13];
    let mut peak: f64 = 0.;
    let mut end = 0;
    for ms in 1..=2500 {
        let f = r.go(bare(), 1);
        peak = peak.max((r.pose[13] - origin).abs());
        assert_eq!(f.command[0], 0.);
        if f.ready { end = ms; break; }
    }
    println!("gradual release excursion={:.2} mm, ready={end} ms", peak * 1000.);
    assert!(peak < 0.001 && end > 0);
}

#[test]
fn spring_release_has_visible_damped_travel_after_command_smoothing() {
    // Measure the integrated command, not the virtual spring's target.
    fn trace(id: u8, push: f64, ms: usize) -> (Vec<f64>, usize) {
        let mut r = Rig::new();
        r.choose(id);
        let f = r.go(PadControls { ly: -push, ..bare() }, ms);
        assert_eq!(f.mode, Choice { id });
        let origin = r.pose[12];
        let mut forward = true;
        let mut turns = Vec::new();
        for t in 1..=8000 {
            let f = r.go(bare(), 1);
            let v = f.command[0];
            if v != 0. && (v > 0.) != forward {
                turns.push((r.pose[12] - origin) * 1000.);
                forward = !forward;
            }
            if f.ready {
                println!("mode={id} push={push} hold={ms} ms turns_mm={turns:.2?} ready={t} ms");
                return (turns, t);
            }
        }
        panic!("spring did not settle");
    }

    let (standard, _) = trace(0, 1., 500);
    let (challenge, ready) = trace(2, 1., 1200);
    let (partial, early) = trace(2, 0.6, 1000);
    assert!(standard.is_empty());
    assert!(challenge.len() >= 4 && partial.len() >= 2);
    let back = challenge[0] - challenge[1];
    let rebound = challenge[2] - challenge[1];
    let second = challenge[2] - challenge[3];
    assert!((12.0..18.0).contains(&back));
    assert!(back > rebound && rebound > second && second > 4.);
    assert!((4.0..back).contains(&(partial[0] - partial[1])));
    assert!(ready > 4000 && early < ready);
}

#[test]
fn brake_lift_and_exit_cancel_spring_without_replaying_it() {
    for interrupt in [
        PadControls { rb: true, ..bare() },
        PadControls { ry: -1., ..bare() },
        PadControls { x: true, ..bare() },
    ] {
        let mut r = Rig::new();
        r.choose(2);
        r.go(PadControls { ly: -1., ..bare() }, 500);
        assert!(r.go(bare(), 950).command[0] < -0.005);
        let before = r.go(interrupt, 1);
        assert_eq!(before.target, [0.; 2]);
        let rest = r.go(bare(), 1100);
        assert_eq!(rest.command, [0.; 6]);
        assert_eq!(rest.done, interrupt.x);
        assert_eq!(r.go(bare(), 4000).pos, rest.pos);
    }
}

#[test]
fn six_modes_settle_and_switch_without_residual_motion() {
    for id in 1..=6 {
        let mut r = Rig::new();
        assert_eq!(r.choose(id).mode.id,id);
        r.go(PadControls { lx: 1., ..bare() }, 500);
        let f = r.go(bare(), 8000);
        assert!(f.ready && f.pos[1]< -0.001,"mode {id} ready {}",f.ready);
        let n = r.choose(1);
        assert_eq!(n.mode.id,(id+1)%7);
        assert_eq!(n.pos,f.pos);
    }
}

#[test]
fn fine_motion_orientation_and_stick_lockout() {
    let mut r = Rig::new();
    let f =
        r.go(PadControls { ly: -1., lb: true, rx: 1., ..bare() },
            500);
    assert!((f.target[0] - 0.009).abs() < 1e-9);
    assert_eq!(f.command[3..], [0.; 3]);
    let f = r.go(PadControls { rt: 1., ..bare() }, 500);
    assert!(f.command[5] < 0.);
    let f = r.go(PadControls { lt: 0.5, rt: 1., ..bare() }, 1000);
    assert_eq!(f.command[5], 0.);
    let f = r.go(PadControls { lt: 1., ..bare() }, 500);
    assert!(f.command[5] > 0.);
    r.go(bare(), 1000);
    let vertical = r.go(PadControls { lx: 1., ry: 1., rt: 1., ..bare() }, 500);
    assert_eq!(vertical.command[..2], [0.; 2]);
    assert_eq!(vertical.command[3..], [0.; 3]);
    assert!(vertical.command[2] < 0.);
}

#[test]
fn invalid_pose_or_interrupted_hand_stops_the_session() {
    let mut r = Rig::new();
    r.pose[12] = f64::NAN;
    assert!(r.go(bare(), 1).done);
    for abort in [true, false] {
        let mut r = Rig::new();
        let open = PadControls { y: true, ..bare() };
        assert_eq!(r.go(open, 600).phase, Phase::Opening);
        assert!(r.go(PadControls { rb: abort, ..open }, 5100).done);
        assert!(r.grip.stop_requested.load(Ordering::Acquire));
        assert!(!r.grip.open_requested.load(Ordering::Acquire));
    }
}

#[test]
fn fixed_amplitude_frequency_sweep() {
    fn gain(omega: f64) -> f64 {
        let mut f = Feel::default();
        let mode = Choice { id: 6 };
        let mut energy = [0.; 2];
        for i in 0..16000 {
            // 1 mm virtual position sine, differentiated into the velocity input.
            let v = 0.001 * omega * (omega * i as f64 * 0.001).cos();
            let out = f.tick(mode, [v / mode.speed_limit(), 0.], [0.; 2], 0.001);
            if i >= 6000 { energy[0] += v * v; energy[1] += out[0] * out[0]; }
        }
        (energy[1] / energy[0]).sqrt()
    }
    let sweep = [2., 4., 6., 7.7, 8., 10., 12., 16.].map(gain);
    let peak = sweep.iter().copied().fold(0., f64::max);
    println!("Sampled resonance peak: {peak:.3}");
    assert!((2.4..2.7).contains(&peak));
    assert!(sweep[3] > sweep[1] && sweep[3] > sweep[6]);
}


#[test]
fn aim_metrics_only_measure_accepted_stick_inputs() {
    let mut r = Rig::new();
    r.choose(2);
    r.go(PadControls { lx: 0.75, ..bare() }, 300);
    let coast = r.go(bare(), 750);
    assert_eq!(coast.stats.reversals, 0);
    r.go(PadControls { lx: -0.7, ..bare() }, 150);
    r.go(PadControls { rb: true, ..bare() }, 200);
    let f = r.go(bare(), 1000);
    assert_eq!((f.stats.reversals, f.stats.brakes), (1, 1));
    let vertical = r.go(PadControls { lx: 1., ry: 1., ..bare() }, 500);
    assert_eq!((vertical.stats.reversals, vertical.stats.brakes), (1, 1));
}
