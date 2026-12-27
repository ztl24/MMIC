//! Windows controller polling, independent of SDL, window focus and audio.
use super::{PadSnapshot, XboxShared};
use std::{sync::{Arc, atomic::Ordering}, thread::{self, JoinHandle}, time::Duration};

#[derive(Default)]
#[repr(C)]
struct Gamepad {
    buttons: u16,
    lt: u8,
    rt: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
}

#[derive(Default)]
#[repr(C)]
struct State {
    packet: u32,
    pad: Gamepad,
}

// The bundled Windows GNU linker does not ship an XInput import library.
// Generate the import directly from this declaration for the same system DLL.
#[cfg_attr(target_env = "gnu", link(name = "xinput1_4", kind = "raw-dylib"))]
#[cfg_attr(not(target_env = "gnu"), link(name = "xinput1_4"))]
unsafe extern "system" {
    fn XInputGetState(index: u32, state: *mut State) -> u32;
}

fn read(index: u32) -> Option<Gamepad> {
    let mut state = State::default();
    // SAFETY: repr(C) matches XINPUT_STATE, and state is writable for the call.
    let status = unsafe { XInputGetState(index, &mut state) };
    (status == 0).then_some(state.pad)
}

fn controls(g: Gamepad) -> PadSnapshot {
    // XInput uses positive Y for up. The shared mapper expects down-positive Y.
    let axis = |v: i16| (f64::from(v) / 32767.0).clamp(-1.0, 1.0);
    PadSnapshot {
        connected: true,
        lx: axis(g.lx),
        ly: -axis(g.ly),
        rx: axis(g.rx),
        ry: -axis(g.ry),
        lt: f64::from(g.lt) / 255.0,
        rt: f64::from(g.rt) / 255.0,
        a: g.buttons & 0x1000 != 0,
        b: g.buttons & 0x2000 != 0,
        x: g.buttons & 0x4000 != 0,
        y: g.buttons & 0x8000 != 0,
        dpup: g.buttons & 1 != 0,
        dpdown: g.buttons & 2 != 0,
        dpleft: g.buttons & 4 != 0,
        dpright: g.buttons & 8 != 0,
        start: g.buttons & 0x10 != 0,
        back: g.buttons & 0x20 != 0,
        lb: g.buttons & 0x100 != 0,
        rb: g.buttons & 0x200 != 0,
        ..PadSnapshot::default()
    }
}

pub(super) fn spawn(shared: Arc<XboxShared>) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new().name("xinput".into()).spawn(move || {
        let slot = loop {
            if shared.stopping.load(Ordering::Acquire) { return; }
            let mut found = (0..4).filter(|&i| read(i).is_some());
            match (found.next(), found.next()) {
                (Some(i), None) => break i,
                (Some(_), Some(_)) => {
                    shared.mark_bridge_failure("Multiple XInput controllers. Leave only the intended one connected.".into());
                }
                _ => {}
            }
            thread::sleep(Duration::from_millis(200));
        };
        let mut first = true;
        while !shared.stopping.load(Ordering::Acquire) {
            let Some(gamepad) = read(slot) else {
                // Never fall through to another controller during a session.
                shared.mark_bridge_failure("XInput disconnected. Exit and restart after reconnecting.".into());
                return;
            };
            let mut pad = controls(gamepad);
            if first {
                pad.name = format!("Windows XInput slot {slot}");
                shared.update(pad);
                first = false;
            } else {
                // Successful reads of a held/centered pad also refresh the timestamp.
                shared.publish(pad, shared.stamp_ms());
            }
            thread::sleep(Duration::from_millis(5));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_game_buttons_independently() {
        for (i, bit) in [1, 2, 4, 8, 0x10, 0x20, 0x100, 0x200].into_iter().enumerate() {
            let p = controls(Gamepad { buttons: bit, ..Default::default() });
            let mapped = [p.dpup, p.dpdown, p.dpleft, p.dpright, p.start, p.back, p.lb, p.rb];
            assert!(mapped[i]);
            assert_eq!(mapped.iter().filter(|b| **b).count(), 1);
            assert!(!(p.a || p.b || p.x || p.y));
        }
    }

    #[test]
    fn layout_axes_triggers_and_buttons() {
        assert_eq!(std::mem::size_of::<State>(), 16);
        let pad = controls(Gamepad {
            buttons: 0x9000, lx: i16::MIN, ly: i16::MAX,
            rx: i16::MAX, ry: i16::MIN, lt: 0, rt: 255,
        });
        assert_eq!([pad.lx, pad.ly, pad.rx, pad.ry], [-1., -1., 1., 1.]);
        assert_eq!((pad.lt, pad.rt), (0., 1.));
        assert!(pad.a && !pad.b && !pad.x && pad.y);
    }
}
