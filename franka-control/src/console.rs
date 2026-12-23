//! Scheduling and terminal input for Xbox and WASD sessions.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use crossterm::terminal;
use robot_behavior::{RobotException, RobotResult};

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

pub(crate) fn spawn_quit_listener(quit: Arc<AtomicBool>) -> JoinHandle<()> {
    spawn_listener(quit, |_| {})
}

pub(crate) fn spawn_listener(
    quit: Arc<AtomicBool>,
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> JoinHandle<()> {
    thread::spawn(move || {
        while !quit.load(Ordering::Relaxed) {
            match event::poll(Duration::from_millis(10)) {
                Ok(false) => continue,
                Err(_) => break,
                Ok(true) => match event::read() {
                    Ok(Event::Key(key)) if key.code == KeyCode::Esc
                            || matches!(key.code, KeyCode::Char('q' | 'Q'))
                            || (key.modifiers.contains(KeyModifiers::CONTROL)
                                && matches!(key.code, KeyCode::Char('c' | 'C'))) => break,
                    Ok(event) => on_event(event),
                    Err(_) => break,
                },
            }
        }
        quit.store(true, Ordering::Release);
    })
}
