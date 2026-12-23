//! Manual five-mode game and independent Xbox and WASD control.
#[cfg(feature = "fci-timing")]
mod timing;
mod console;
mod wasd;
mod xbox;

use franka_rust::{FrankaEmika, types::robot_state::RobotMode};
use robot_behavior::{Robot, RobotException, RobotResult};
use std::time::Duration;

const DEFAULT_ROBOT_IP: &str = "172.16.0.2";

const USAGE: &str = "usage:
  franka-control manual-demo          offline keyboard
  franka-control manual-demo --pad    offline Xbox
  franka-control manual <robot_ip>    live five-mode game (IPv4)
  franka-control xbox [robot_ip]      direct Xbox control
  franka-control wasd [robot_ip]      live XY jog (W/A/S/D, Q/Esc/Ctrl+C quit)
  franka-control pad-test             offline direct Xbox check
  franka-control status [robot_ip]    read-only state
  franka-control raw [robot_ip]       read-only state and errors";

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

#[derive(Debug, PartialEq)]
enum Command<'a> {
    Xbox(&'a str),
    Wasd(&'a str),
    Manual(&'a str),
    Demo { keyboard: bool },
    PadTest,
    Status { ip: &'a str, detailed: bool },
    Help,
}

fn parse(args: &[String]) -> Option<Command<'_>> {
    let (cmd, rest) = args.split_first()?;
    let ip = rest.first().map(String::as_str).unwrap_or(DEFAULT_ROBOT_IP);
    Some(match (cmd.as_str(), rest.len()) {
        ("xbox", 0 | 1) => Command::Xbox(ip),
        ("wasd", 0 | 1) if ip.parse::<std::net::Ipv4Addr>().is_ok() => Command::Wasd(ip),
        ("manual", 1) if ip.parse::<std::net::Ipv4Addr>().is_ok() => Command::Manual(ip),
        ("manual-demo", 0) => Command::Demo { keyboard: true },
        ("manual-demo", 1) if rest[0] == "--pad" => Command::Demo { keyboard: false },
        ("pad-test", 0) => Command::PadTest,
        ("status" | "raw", 0 | 1) => Command::Status { ip, detailed: cmd == "raw" },
        ("--help" | "-h", 0) => Command::Help,
        _ => return None,
    })
}

fn main() -> RobotResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let Some(command) = parse(&args) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    match command {
        Command::Xbox(ip) => xbox::run(ip),
        Command::Wasd(ip) => wasd::run(ip),
        Command::Manual(ip) => xbox::game::run(Some(ip), false),
        Command::Demo { keyboard } => xbox::game::run(None, keyboard),
        Command::PadTest => xbox::pad_test(),
        Command::Status { ip, detailed } => status(ip, detailed),
        Command::Help => {
            println!("{USAGE}");
            Ok(())
        }
    }
}

#[test]
fn direct_controls_stay_separate_from_the_game() {
    let ip = "172.16.0.2";
    assert_eq!(parse(&["xbox".into(), ip.into()]), Some(Command::Xbox(ip)));
    assert_eq!(parse(&["xbox".into()]), Some(Command::Xbox(ip)));
    assert_eq!(parse(&["wasd".into()]), Some(Command::Wasd(ip)));
    assert_eq!(parse(&["wasd".into(), "172.16.0.3".into()]), Some(Command::Wasd("172.16.0.3")));
    assert_eq!(parse(&["wasd".into(), "--selftest".into()]), None);
    assert_eq!(parse(&["manual".into(), ip.into()]), Some(Command::Manual(ip)));
    assert_eq!(parse(&["manual-demo".into()]), Some(Command::Demo { keyboard: true }));
    assert_eq!(parse(&["manual-demo".into(), "--pad".into()]), Some(Command::Demo { keyboard: false }));
    assert_eq!(parse(&["manual-demo".into(), ip.into()]), None);
    assert_eq!(parse(&["game".into(), ip.into()]), None);
}

fn invalid(message: impl Into<String>) -> RobotException {
    RobotException::CommandException(message.into())
}

fn status(ip: &str, detailed: bool) -> RobotResult<()> {
    let state = FrankaEmika::new(ip).read_state()?;
    print_state(&state);
    if detailed {
        println!("current_errors: {:?}", state.current_errors);
        println!("last_motion_errors: {:?}", state.last_motion_errors);
        println!("configured m_ee [kg]: {} F_x_Cee [m]: {:?}", state.m_ee, state.x_ee);
        println!("configured m_load [kg]: {} F_x_Cload [m]: {:?}", state.m_load, state.x_load);
        println!("tau_ext_hat_filtered [Nm]: {:?}", state.tau_ext_hat_filtered);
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
    }
    Ok(())
}
