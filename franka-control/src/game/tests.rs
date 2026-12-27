use super::{
    feel::{Choice, Feel, HORIZONTAL_LIMIT_M_S},
    home::{HomeStage, TOLERANCE_M},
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
    assert!(go(bare(), 7500).ready);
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
    let mut reader = PadReader::default();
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
        reader.shared.publish(p, reader.shared.stamp_ms());
        let (q, ok) = reader.poll_controls(PAD_STALE_MS);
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
        for _ in 0..1000 { speed = f.tick(m, [0.5, 0.], 1., [0.; 2], 0.001)[0]; }
        let mut end = 0.;
        for _ in 0..500 { end = f.tick(m, [0., 0.], 1., [0.; 2], 0.001)[0]; }
        let ratio = if id == 1 { (-0.5_f64 / 1.1).exp() } else { 1. };
        assert!((end/speed-ratio).abs()<0.002);
        for _ in 0..7000 { f.tick(m, [0., 0.], 1., [0.; 2], 0.001); }
        assert!(f.quiet());
    }
}

#[test]
fn spring_step_response_peak() {
    let mut feel = Feel::default();
    let mode = Choice { id: 2 };
    let input = 0.009 / HORIZONTAL_LIMIT_M_S;
    let mut peak = 0f64;
    for _ in 0..8000 {
        let v = feel.tick(mode, [input, 0.], 1., [0.; 2], 0.001)[0];
        peak = peak.max(v);
    }
    assert!((0.012..0.013).contains(&peak));
}

#[test]
fn variable_dt_random_delay_preserves_short_pulses_in_order() {
    let mut f = Feel::default();
    let mode = Choice { id: 4 };
    let mut delays = Vec::new();
    for _ in 0..10 {
        let mut time = 0.;
        let mut area = [0.; 2];
        let mut first = None;
        for k in 0..350 {
            let dt = [0.0005, 0.001, 0.002, 0.004][k % 4];
            let u = if time < 0.05 { [1., 0.] }
                else if time < 0.10 { [0., 1.] } else { [0.; 2] };
            let v = f.tick(mode, u, 1., [0.; 2], dt);
            if k == 0 { delays.push(f.delay_ms); }
            let lag = f64::from(*delays.last().unwrap()) * 0.001;
            assert!((0.120..=0.300).contains(&lag));
            assert!(!f.dropping());
            if time + dt <= lag + 1e-12 { assert_eq!(v,[0.;2]); assert!(!f.quiet()); }
            if v[0] > 0. { first.get_or_insert(time + dt); }
            if v[1] > 0. { assert!(first.is_some()); }
            for j in 0..2 { area[j] += (u[j] * HORIZONTAL_LIMIT_M_S - v[j]) * dt; }
            time += dt;
        }
        let start = first.unwrap();
        let lag = f64::from(*delays.last().unwrap()) * 0.001;
        assert!(start >= lag && start <= lag + 0.004 + 1e-12);
        assert!(area.iter().all(|x| x.abs() < 1e-10));
        assert!(f.quiet() && f.delay_ms == 0 && f.preview == [0.; 2]);
    }
    assert!(delays.windows(2).any(|d| d[0] != d[1]));
}

#[test]
fn delay_bursts_discard_pending_and_lost_axes_without_replay() {
    let mut f = Feel::default();
    let mode = Choice { id: 4 };
    let mut gaps = Vec::new();
    for dt in [0.0005, 0.001, 0.004, 0.010] {
        let mut elapsed = 0.;
        while !f.dropping() {
            let v = f.tick(mode, [1., 0.], 1., [0.; 2], dt);
            elapsed += dt;
            assert!(elapsed <= 3.5 + dt);
            if f.dropping() { assert_eq!(v, [0.; 2]); }
            else if elapsed > 0.31 { assert!((v[0] - HORIZONTAL_LIMIT_M_S).abs() < 1e-12 && v[1] == 0.); }
        }
        assert!(elapsed >= 1.5 - 1e-9);
        assert_eq!(f.preview, [0.; 2]);
        let mut gap = 0.;
        while f.dropping() {
            // A second direction is pressed only during the lost interval.
            let u = if gap < 0.12 { [0., -1.] } else { [0.; 2] };
            assert_eq!(f.tick(mode, u, 1., [0.; 2], dt), [0.; 2]);
            assert_eq!(f.preview, [0.; 2]);
            gap += dt;
            assert!(gap <= 0.420 + dt);
        }
        assert!(gap >= 0.180 - 1e-9);
        gaps.push(gap);
        for _ in 0..800 { assert_eq!(f.tick(mode, [0.; 2], 1., [0.; 2], dt), [0.; 2]); }
    }
    assert!(gaps.windows(2).any(|w| w[0] != w[1]));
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
            -STICK_DEADZONE - (1. - STICK_DEADZONE) * speed / HORIZONTAL_LIMIT_M_S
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
    for id in 0..Choice::COUNT {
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
                    (if axis == 2 { MAX_VERTICAL_SPEED_M_S } else { HORIZONTAL_LIMIT_M_S }, MAX_LINEAR_ACCEL_M_S2)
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
    for id in 0..Choice::COUNT {
        let mut r = Rig::new();
        let limit = 0.100;
        assert_eq!(r.choose(id).horizontal_limit_mm_s, limit * 1000.);
        for (lx, ly) in [(0., -1.), (-1., -1.), (-1., 0.), (1., 1.)] {
            let mut speed = 0.;
            let mut peak = 0.0_f64;
            // Space retains its 12 mm/s² thrust and needs longer to turn at full speed.
            let ticks = if id == 3 { 35000 } else { 12000 };
            for _ in 0..ticks {
                let f = r.go(PadControls { lx, ly, ..bare() }, 1);
                speed = f.command[0].hypot(f.command[1]);
                peak = peak.max(speed);
                assert!(speed <= limit + 1e-12, "mode {id}, speed {speed}");
            }
            // A burst can interrupt the final sample of the delay mode.
            if id == 4 { speed = peak; }
            assert!((speed - limit).abs() < 0.00001, "mode {id}, speed {speed}");
        }
        let lift = r.go(PadControls { ry: -1., ..bare() }, 1500);
        assert_eq!(lift.command[2], 0.030);
    }
}

#[test]
fn manual_all_modes_allow_vertical_jog_without_alignment_or_return() {
    for id in 0..Choice::COUNT {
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
    assert_eq!(r.grip.open_requested.load(Ordering::Acquire), 1);
    r.go(bare(), 250);
    assert_eq!(r.grip.open_requested.load(Ordering::Acquire), 0);
    assert_eq!(r.go(open, 600).phase, Phase::Opening);
    assert_eq!(r.grip.open_requested.load(Ordering::Acquire), 2);
    // The interrupted move's late acknowledgement cannot complete the new one.
    r.grip.open_completed.store(1, Ordering::Release);
    let pending = r.go(open, 100);
    assert_eq!(pending.phase, Phase::Opening);
    assert_eq!(pending.deliveries, 0);
    assert!(pending.carrying && !pending.ready);
    r.grip.open_completed.store(2, Ordering::Release);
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
    assert_eq!(r.grip.open_requested.load(Ordering::Acquire), 0);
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
    assert_eq!(f.preview.unwrap().id, 5);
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
fn delay_restarts_with_new_input_and_real_stop_paths_preempt_loss() {
    let push = PadControls { ly: -1., ..bare() };
    for action in ["resume", "brake", "lift", "exit", "disconnect"] {
        let mut r = Rig::new();
        r.choose(4);
        let lost = (0..3600).map(|_| r.go(push, 1)).find(|f| f.simulated_loss).unwrap();
        assert_eq!(lost.target, [0.; 2]);
        assert_eq!(lost.queued, [0.; 2]);
        assert!(lost.command[0] > 0.05); // Continue braking via the usual smoother.
        let mut p = PadControls { lx: 1., ..bare() };
        match action {
            "resume" => {
                let first = (0..430).map(|_| r.go(p, 1)).find(|f| !f.simulated_loss).unwrap();
                assert!((120..=300).contains(&first.delay_ms));
                assert_eq!(first.target, [0.; 2]);
                assert_eq!(r.go(p, first.delay_ms as usize - 1).target, [0.; 2]);
                let resumed = r.go(p, 1);
                assert_eq!(resumed.target[0], 0.);
                // A turn reserves speed for the previous axis until it brakes.
                assert!(resumed.target[1] < -0.059);
                assert!((r.go(p, 1300).command[1] + HORIZONTAL_LIMIT_M_S).abs() < 1e-6);
                continue;
            }
            "brake" => p.rb = true,
            "lift" => p.ry = -1.,
            "exit" => p.x = true,
            _ => {}
        }
        let f = r.game.tick(p, action != "disconnect", Some(r.pose), T, &r.grip, false);
        assert!(!f.simulated_loss && f.delay_ms == 0);
        assert_eq!(f.queued, [0.; 2]);
        assert_eq!(f.target, [0.; 2]);
        if action == "lift" { assert!(f.command[2] > 0.); }
        if action == "brake" { assert!(f.braking); }
        assert_eq!(f.phase == Phase::Stop, p.x || action == "disconnect");
        assert_eq!(r.go(bare(), 1500).command, [0.; 6]);
    }
}

#[test]
fn mud_holds_until_breakaway_then_slides_on_a_light_stick() {
    let mut r = Rig::new();
    r.choose(5);
    let push = |depth: f64| PadControls { ly: -depth, ..bare() };
    assert_eq!(r.go(push(0.59), 1500).command, [0.; 6]);
    assert_eq!(r.go(push(0.60), 449).command, [0.; 6]);
    assert_eq!(r.go(push(0.60), 1).mud_progress, 1.);
    let slide = r.go(push(0.40), 1200);
    assert!((slide.command[0] - 0.020).abs() < 1e-9);
    assert_eq!(r.go(push(0.25), 1).mud_progress, 0.);
    assert_eq!(r.go(push(0.40), 1200).command, [0.; 6]);
    assert_eq!(r.go(push(1.), 219).command, [0.; 6]);
    assert_eq!(r.go(push(1.), 1).target, [HORIZONTAL_LIMIT_M_S, 0.]);
    let turn = r.go(push(-0.40), 1);
    assert_eq!(turn.mud_progress, 0.);
    assert_eq!(turn.target, [0.; 2]);
    assert_eq!(r.go(push(-0.40), 1200).command, [0.; 6]);
}

#[test]
fn mud_breakaway_is_radial_and_independent_of_fine_control_and_tick_rate() {
    let mut r = Rig::new();
    r.choose(5);
    let diagonal = PadControls { lx: 0.5, ly: -0.5, lb: true, ..bare() };
    let mut elapsed = 0.;
    for i in 0..500 {
        let period = Duration::from_micros([500, 1000, 4000, 2000][i % 4]);
        let f = r.game.tick(diagonal, true, Some(r.pose), period, &r.grip, false);
        elapsed += period.as_secs_f64();
        if f.mud_progress == 1. { break; }
        assert_eq!(f.target, [0.; 2]);
    }
    assert!((0.388..0.393).contains(&elapsed));
    let slide = r.go(diagonal, 1200);
    assert!(slide.command[0] > 0.007 && slide.command[0] == -slide.command[1]);
    let fine = r.go(PadControls { lx: 1., ly: -1., ..diagonal }, 1200);
    assert!((fine.command[0].hypot(fine.command[1]) - 0.030).abs() < 1e-9);
}

#[test]
fn mud_cancels_unfinished_push_without_later_motion() {
    let push = PadControls { ly: -1., ..bare() };
    for interrupt in [bare(), PadControls { rb: true, ..push },
        PadControls { ry: -1., ..push }, PadControls { x: true, ..push }] {
        let mut r = Rig::new();
        r.choose(5);
        assert!(r.go(push, 210).mud_progress > 0.9);
        assert_eq!(r.go(interrupt, 1).mud_progress, 0.);
        let rest = r.go(bare(), 1200);
        assert_eq!(rest.pos[..2], [0.; 2]);
        assert_eq!(rest.done, interrupt.x);
        if !rest.done { assert_eq!(r.go(push, 200).command, [0.; 6]); }
    }
}

#[test]
fn mud_coasts_less_than_ice_after_full_speed_release() {
    let coast = |id| {
        let mut r = Rig::new();
        r.choose(id);
        let start = r.go(PadControls { ly: -1., ..bare() }, 5500);
        assert!(start.command[0] > 0.0999);
        let stop = r.go(bare(), 8000);
        assert!(stop.ready);
        (stop.pos[0] - start.pos[0]) * 1000.
    };
    let (mud, ice) = (coast(5), coast(1));
    println!("Full speed release, mud {mud:.2} mm, ice {ice:.2} mm");
    assert!((45.0..46.0).contains(&mud) && (110.0..145.0).contains(&ice));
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
    assert!(released < 0.0022 && (released - braked).abs() < 0.00005);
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
        for t in 1..=19000 {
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
    let (challenge, ready) = trace(2, 1., 1800);
    let (partial, early) = trace(2, 0.6, 1000);
    assert!(standard.is_empty());
    assert!(challenge.len() >= 10 && partial.len() >= 6);
    let back = challenge[0] - challenge[1];
    let rebound = challenge[2] - challenge[1];
    let second = challenge[2] - challenge[3];
    assert!((39.0..42.0).contains(&back));
    assert!(back > rebound && rebound > second && second > 30.);
    assert!((4.0..back).contains(&(partial[0] - partial[1])));
    assert!(ready > 15000 && early < ready);
    let mut previous = 0.;
    for percent in [60, 70, 80, 90, 100] {
        let push = STICK_DEADZONE + (1. - STICK_DEADZONE) * percent as f64 / 100.;
        let (turns, _) = trace(2, push, 2000);
        let travel = turns[0] - turns[1];
        assert!(travel > turns[2] - turns[1], "growing rebound at {percent} mm/s");
        assert!(travel > previous, "release {percent} mm/s, travel {travel}");
        previous = travel;
    }
}

#[test]
fn full_countersteer_crosses_zero_and_reverses_in_every_mode() {
    for id in 0..Choice::COUNT {
        let mut r = Rig::new();
        r.choose(id);
        let ms = match id { 3 => 9500, 4 => 1490, _ => 6000 };
        let forward = r.go(PadControls { ly: -1., ..bare() }, ms);
        assert!(forward.command[0] > 0.0999);
        let origin = r.pose[12];
        let reverse = PadControls { ly: 1., ..bare() };
        let crossing = (1..=9000).find(|_| r.go(reverse, 1).command[0] < 0.)
            .expect("held countersteer should reverse direction");
        let distance = (r.pose[12] - origin) * 1000.;
        println!("mode={id} reverse after {crossing} ms, forward={distance:.2} mm");
        if id == 1 { assert!(distance < 75.); }
        if id == 3 { assert!((8300..8800).contains(&crossing)); }
    }
}

#[test]
fn full_speed_release_and_braking_in_all_modes() {
    for id in 0..Choice::COUNT {
        for rb in [false, true] {
            let mut r = Rig::new();
            r.choose(id);
            let push = PadControls { ly: -1., ..bare() };
            let ms = match id { 3 => 9500, 4 => 1490, _ => 6000 };
            let moving = r.go(push, ms);
            assert!(moving.command[0] > 0.0999, "mode {id}: {:?}", moving.command);
            let origin = r.pose[12];
            let mut far = 0.0_f64;
            let mut ready = 0;
            for t in 1..=19000 {
                let f = r.go(PadControls { rb: rb && t == 1, ..bare() }, 1);
                assert!(f.command[0].abs() <= 0.100 + 1e-12);
                far = far.max((r.pose[12] - origin) * 1000.);
                if f.ready { ready = t; break; }
            }
            println!("mode={id} rb={rb} forward={far:.2} mm ready={ready} ms");
            assert!(ready > 0);
            if rb { assert!(far < 46. && ready < 1600); }
        }
    }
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
fn challenge_modes_settle_and_switch_without_residual_motion() {
    for id in 1..Choice::COUNT {
        let mut r = Rig::new();
        assert_eq!(r.choose(id).mode.id,id);
        r.go(PadControls { lx: 1., ..bare() }, 500);
        let f = r.go(bare(), if id == 2 { 15000 } else { 8000 });
        assert!(f.ready && f.pos[1]< -0.001,"mode {id} ready {}",f.ready);
        let n = r.choose(1);
        assert_eq!(n.mode.id, (id + 1) % Choice::COUNT);
        assert_eq!(n.pos,f.pos);
    }
}

#[test]
fn fine_motion_orientation_and_stick_lockout() {
    let mut r = Rig::new();
    let f =
        r.go(PadControls { ly: -1., lb: true, rx: 1., ..bare() },
            500);
    assert!((f.target[0] - 0.030).abs() < 1e-9);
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
        assert_eq!(r.grip.open_requested.load(Ordering::Acquire), 0);
    }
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

#[test]
fn return_uses_the_higher_plane_in_every_mode_and_preserves_hand_and_yaw() {
    let home = PadControls { a: true, ..bare() };
    for mode in 0..Choice::COUNT {
        for z in [-0.065, 0., 0.065] {
            let mut r = Rig::new();
            r.choose(mode);
            // Start from a nonzero base position and a nonzero yaw.
            r.pose[0] = 0.8;
            r.pose[1] = 0.6;
            r.pose[4] = 0.6;
            r.pose[5] = -0.8;
            r.pose[12] += 0.135;
            r.pose[13] -= 0.181;
            r.pose[14] += z;
            r.go(bare(), 250);
            r.go(PadControls { b: true, ..bare() }, 510);
            r.grip.finish_close(1, Ok(true));
            let start = r.go(bare(), 200);
            assert!(start.carrying && start.ready);
            let held = r.go(home, 500);
            assert_eq!(held.phase, Phase::Aim);
            assert!(!held.ready && held.hold > 0.49);
            let first = r.go(home, 1);
            assert_eq!(first.phase, Phase::Homing);
            let mut legs = Vec::new();
            let mut last = first;
            for _ in 0..18000 {
                // Controller must complete even if A is released immediately.
                let f = r.go(bare(), 1);
                assert_eq!(f.mode.id, mode);
                assert!(f.carrying && f.deliveries == 0);
                assert_eq!(f.angle, start.angle);
                assert_eq!(&f.command[3..], &[0.; 3]);
                assert_eq!(f.queued, [0.; 2]);
                assert!(!f.simulated_loss && f.mud_progress == 0.);
                last = f;
                if f.phase != Phase::Homing { break; }
                assert!(!f.ready);
                if legs.last() != Some(&f.home_stage) { legs.push(f.home_stage); }
                let xy = f.command[0].hypot(f.command[1]);
                assert!(xy <= HORIZONTAL_LIMIT_M_S + 1e-9);
                assert!(f.command[2].abs() <= MAX_VERTICAL_SPEED_M_S + 1e-9);
                if xy > 0. {
                    assert_eq!(f.command[2], 0.);
                    assert!((f.pos[2] - z.max(0.)).abs() < TOLERANCE_M);
                } else if f.command[2] < 0. {
                    assert!(f.pos[0].hypot(f.pos[1]) < TOLERANCE_M);
                }
            }
            let mut expected = vec![HomeStage::Horizontal];
            if z < 0. { expected.insert(0, HomeStage::Raising); }
            if z > 0. { expected.push(HomeStage::Lowering); }
            assert_eq!(legs, expected);
            assert_eq!(last.home_stage, HomeStage::Arrived);
            assert_eq!(last.phase, Phase::Aim);
            assert_eq!(last.command, [0.; 6]);
            let error = last.pos[0].hypot(last.pos[1]).hypot(last.pos[2]);
            assert!(error <= TOLERANCE_M);
            println!("mode={mode:02} z={:+.0} mm legs={legs:?} duration={:.3} s error={:.3} mm",
                z * 1000., last.elapsed - first.elapsed, error * 1000.);
            assert!(r.go(bare(), 200).ready);
            assert_eq!(r.grip.close_request.load(Ordering::Relaxed), 1);
            assert_eq!(r.grip.open_requested.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn return_uses_pose_feedback_even_when_motion_lags_and_periods_vary() {
    let mut r = Rig::new();
    r.pose[12] += 0.115;
    r.pose[13] -= 0.045;
    r.pose[14] -= 0.025;
    assert!(r.go(bare(), 250).ready);
    let home = PadControls { a: true, ..bare() };
    let mut last = r.go(home, 501);
    // Hold the measured position well past the time required to finish a
    // nominal lift. A command integral would have started translating by now.
    for _ in 0..5000 {
        last = r.game.tick(bare(), true, Some(r.pose), T, &r.grip, false);
        assert_eq!(last.home_stage, HomeStage::Raising);
        assert_eq!(&last.command[..2], &[0.; 2]);
    }
    assert!(last.command[2] > 0.);
    let mut translated = false;
    for i in 0..5000 {
        let period = Duration::from_micros([500, 1000, 5000, 10000][i % 4]);
        for j in 0..3 {
            r.pose[12 + j] += last.command[j] * period.as_secs_f64();
        }
        last = r.game.tick(bare(), true, Some(r.pose), period, &r.grip, false);
        if last.home_stage == HomeStage::Horizontal {
            translated = true;
            assert!(last.pos[2].abs() < TOLERANCE_M);
            assert_eq!(last.command[2], 0.);
        }
        if last.phase != Phase::Homing { break; }
    }
    assert!(translated);
    assert_eq!(last.home_stage, HomeStage::Arrived);
    assert_eq!(last.command, [0.; 6]);
    assert!(last.pos[0].hypot(last.pos[1]).hypot(last.pos[2]) <= TOLERANCE_M);
    assert_eq!(r.go(bare(), 1000).pos, last.pos);
}

#[test]
fn homing_ignores_manual_inputs_and_cancels_without_replay_or_stats() {
    let mut r = Rig::new();
    r.choose(4);
    r.go(PadControls { ly: -1., ..bare() }, 1400);
    assert!(r.go(bare(), 2500).ready);
    let home = PadControls { a: true, ..bare() };
    let start = r.go(home, 501);
    assert_eq!(start.phase, Phase::Homing);
    let other = PadControls { ly: 1., b: true, rt: 1., dpleft: true, ..bare() };
    let f = r.go(other, 550);
    assert_eq!(f.phase, Phase::Homing);
    assert_eq!(f.stats.seconds, start.stats.seconds);
    assert_eq!((f.stats.reversals, f.stats.brakes), (0, 0));
    assert_eq!(f.command[5], 0.);
    assert!(f.preview.is_none());
    assert_eq!(r.grip.close_request.load(Ordering::Relaxed), 0);
    let cancel = r.go(PadControls { rb: true, ..home }, 1);
    assert_eq!(cancel.home_stage, HomeStage::Cancelled);
    assert_eq!(cancel.stats.brakes, 0);
    let held = r.go(home, 2500);
    assert_eq!(held.phase, Phase::Aim);
    assert!(!held.ready && held.pos[0] > TOLERANCE_M);
    assert_eq!(held.command, [0.; 6]);
    assert_eq!(r.go(bare(), 1000).pos, held.pos);
    assert_eq!(r.go(home, 501).phase, Phase::Homing);
    let stop = r.go(PadControls { x: true, ..bare() }, 1);
    assert_eq!(stop.phase, Phase::Stop);
    assert!(r.go(bare(), 1000).done);
}

#[test]
fn home_actions_require_independent_holds_and_only_trigger_once() {
    let home = PadControls { a: true, ..bare() };
    let mut r = Rig::new();
    r.go(home, 400);
    r.go(PadControls { b: true, ..bare() }, 600);
    assert_eq!(r.grip.close_request.load(Ordering::Relaxed), 0);
    assert!(r.go(bare(), 200).ready);
    let same = r.go(home, 501);
    assert_eq!(same.home_stage, HomeStage::Arrived);
    assert_eq!(same.command, [0.; 6]);
    let held = r.go(home, 2000);
    assert!(!held.ready && held.home_stage == HomeStage::Idle);
    assert!(r.go(bare(), 250).ready);
    let preview = r.go(PadControls { dpleft: true, ..bare() }, 20);
    assert!(preview.preview.is_some() && !preview.ready);
    assert_eq!(r.go(home, 900).phase, Phase::Aim);
    r.go(PadControls { back: true, ..bare() }, 1);
    r.go(bare(), 200);
    let closing = r.go(PadControls { b: true, ..bare() }, 510);
    assert!(closing.phase == Phase::Closing && !closing.ready);
}

#[test]
fn interrupted_return_does_not_survive_new_session() {
    let mut r = Rig::new();
    r.pose[14] -= 0.045;
    r.go(bare(), 250);
    let home = PadControls { a: true, ..bare() };
    assert_eq!(r.go(home, 750).home_stage, HomeStage::Raising);
    assert_eq!(r.game.tick(bare(), false, Some(r.pose), T, &r.grip, false).phase, Phase::Stop);
    assert!(r.grip.stop_requested.load(Ordering::Acquire));
    r.game = Game::default();
    r.grip = GripperShared::default();
    r.grip.status.store(GRIPPER_READY, Ordering::Release);
    let held = r.go(home, 900);
    assert!(!held.ready && held.home_stage == HomeStage::Idle);
    assert_eq!(held.command, [0.; 6]);
    let restarted = r.go(bare(), 300);
    assert!(restarted.ready && restarted.pos == [0.; 3]);
    assert_eq!(restarted.command, [0.; 6]);
    assert_eq!(r.go(home, 501).home_stage, HomeStage::Arrived);
}

#[test]
fn vertical_only_return_and_missing_pose_do_not_trigger_hand_actions() {
    let home = PadControls { a: true, ..bare() };
    for z in [0.04, -0.04] {
        let mut r = Rig::new();
        r.pose[14] += z;
        r.go(bare(), 250);
        let active = r.go(home, 900);
        assert_eq!(active.home_stage, if z > 0. { HomeStage::Lowering } else { HomeStage::Raising });
        assert_eq!(active.command[..2], [0.; 2]);
        assert!(active.command[2] * z < 0.);
        let abort = r.game.tick(home, true, None, T, &r.grip, false);
        assert_eq!(abort.phase, Phase::Stop);
        assert_eq!(abort.home_stage, HomeStage::Idle);
        let stopped = r.go(home, 1000);
        assert!(stopped.done && stopped.command == [0.; 6]);
        assert_eq!(stopped.reason, abort.reason);
        assert_eq!(r.grip.close_request.load(Ordering::Acquire), 0);
        assert_eq!(r.grip.open_sequence.load(Ordering::Acquire), 0);
    }
}
