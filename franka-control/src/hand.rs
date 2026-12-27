//! Franka Hand commands run on the gripper thread. The blocking high-level
//! move_gripper call cannot observe B being released during an open move.
use super::{
    GRIPPER_CLOSE_FORCE_N, GRIPPER_CLOSE_SPEED_M_S, GRIPPER_OPEN_SPEED_M_S,
    GRIPPER_OPEN_WIDTH_M, GripperShared,
};
use franka_rust::{
    FRANKA_GRIPPER_VERSION, PORT_GRIPPER_COMMAND, PORT_GRIPPER_UDP,
    types::gripper_types::{Command, ConnectData, GraspData, MoveData, Status},
};
use serde::Serialize;
use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs, UdpSocket},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

// The hand protocol uses a 16-bit command followed by a 32-bit id and size.
const HEADER: usize = 10;

pub(super) struct Hand {
    tcp: TcpStream,
    _udp: UdpSocket,
    next_id: u32,
}

impl Hand {
    pub(super) fn connect(ip: &str, shared: &GripperShared) -> io::Result<Self> {
        let udp = UdpSocket::bind(("0.0.0.0", PORT_GRIPPER_UDP))
            .or_else(|_| UdpSocket::bind(("0.0.0.0", 0)))?;
        let udp_port = udp.local_addr()?.port();
        // Bound the wait when a session exits during initialization.
        let cancelled = || shared.stop_requested.load(Ordering::Acquire);
        let mut connection = Err(io::Error::other("no gripper address"));
        for address in (ip, PORT_GRIPPER_COMMAND).to_socket_addrs()? {
            if cancelled() { return Err(io::ErrorKind::Interrupted.into()); }
            connection = TcpStream::connect_timeout(&address, super::CLOSING_TIMEOUT);
            if connection.is_ok() { break; }
        }
        let tcp = connection?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_millis(5)))?;
        tcp.set_write_timeout(Some(Duration::from_millis(100)))?;
        let mut hand = Self { tcp, _udp: udp, next_id: 0 };
        let data = ConnectData { version: FRANKA_GRIPPER_VERSION, udp_port };
        if !hand.command(Command::Connect, data, cancelled)? {
            return Err(io::Error::other("hand rejected connection"));
        }
        Ok(hand)
    }

    pub(super) fn grasp(&mut self, shared: &GripperShared) -> io::Result<bool> {
        // Close towards zero at the fixed force setpoint. For unknown object
        // sizes accept a final gap strictly between zero and the hand span.
        // The stock grasp helper only accepts +/- 10 mm about its target.
        let data = GraspData {
            width: 0.0,
            epsilon: (0.0, GRIPPER_OPEN_WIDTH_M),
            speed: GRIPPER_CLOSE_SPEED_M_S,
            force: GRIPPER_CLOSE_FORCE_N,
        };
        self.command(Command::Grasp, data, || shared.stop_requested.load(Ordering::Acquire))
    }

    pub(super) fn open_while_held(&mut self, shared: &GripperShared, id: u32) -> io::Result<bool> {
        let data = MoveData { width: GRIPPER_OPEN_WIDTH_M, speed: GRIPPER_OPEN_SPEED_M_S };
        let released = || {
            shared.open_requested.load(Ordering::Acquire) != id
                || shared.stop_requested.load(Ordering::Acquire)
        };
        let completed = self.command(Command::Move, data, released)?;
        if !completed && !released() {
            return Err(io::Error::other("hand did not open"));
        }
        Ok(completed)
    }

    fn send(&mut self, cmd: Command, data: impl Serialize) -> io::Result<u32> {
        self.next_id = self.next_id.wrapping_add(1);
        let size = HEADER as u32 + bincode::serialized_size(&data).map_err(io::Error::other)? as u32;
        let bytes = bincode::serialize(&(cmd, self.next_id, size, data)).map_err(io::Error::other)?;
        self.tcp.write_all(&bytes)?;
        Ok(self.next_id)
    }

    fn command(&mut self, cmd: Command, data: impl Serialize, cancel: impl Fn() -> bool) -> io::Result<bool> {
        if cancel() {
            return Ok(false);
        }
        let id = self.send(cmd, data)?;
        let mut stop_id = None;
        let mut stopped = false;
        let mut result = None;
        let mut frame = [0_u8; 64];
        let mut filled = 0;
        let mut size = HEADER;
        let deadline = Instant::now() + super::CLOSING_TIMEOUT;
        loop {
            if stop_id.is_none() && cancel() {
                if cmd == Command::Connect { return Ok(false); }
                stop_id = Some(self.send(Command::Stop, ())?);
            }
            if Instant::now() >= deadline {
                if stop_id.is_none() && cmd != Command::Connect {
                    let _ = self.send(Command::Stop, ());
                }
                return Err(io::Error::new(io::ErrorKind::TimedOut, "hand response timeout"));
            }
            // Preserve partial TCP frames over read timeouts. Stop and Move
            // acknowledgements may arrive in either order on this connection.
            match self.tcp.read(&mut frame[filled..size]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Ok(n) => filled += n,
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock
                    | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => continue,
                Err(e) => return Err(e),
            }
            if filled < size {
                continue;
            }
            if size == HEADER {
                size = u32::from_le_bytes([frame[6], frame[7], frame[8], frame[9]]) as usize;
                if !(HEADER + 2..=frame.len()).contains(&size) {
                    return Err(io::Error::other("invalid hand response size"));
                }
                continue;
            }
            let response_cmd = u16::from_le_bytes([frame[0], frame[1]]);
            let response_id = u32::from_le_bytes([frame[2], frame[3], frame[4], frame[5]]);
            let status: Status = bincode::deserialize(&frame[HEADER..HEADER + 2])
                .map_err(io::Error::other)?;
            if Some(response_id) == stop_id && response_cmd == Command::Stop as u16 {
                if !matches!(status, Status::Success) {
                    return Err(io::Error::other("hand rejected Stop"));
                }
                stopped = true;
            } else if response_id == id && response_cmd == cmd as u16 {
                // A completed Grasp may fail its width check without a Hand fault.
                // Aborted is expected only for a Stop we sent ourselves.
                result = Some(match status {
                    Status::Success => true,
                    Status::Unsuccessful if cmd == Command::Grasp || stop_id.is_some() => false,
                    Status::Aborted if stop_id.is_some() => false,
                    other => return Err(io::Error::other(format!(
                        "hand {cmd:?} #{id}: {other:?} (status {})",
                        u16::from_le_bytes([frame[HEADER], frame[HEADER + 1]])
                    ))),
                });
            } else {
                return Err(io::Error::other("unexpected hand response"));
            }
            if let Some(ok) = result {
                if stop_id.is_none() || stopped {
                    return Ok(ok && !stopped);
                }
            }
            filled = 0;
            size = HEADER;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn cancelled_open_does_not_complete_or_fail_a_new_request() {
        for stop_first in [true, false] {
            let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let tcp = TcpStream::connect(server.local_addr().unwrap()).unwrap();
            tcp.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
            let (mut peer, _) = server.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut hand = Hand {
                tcp, _udp: UdpSocket::bind(("127.0.0.1", 0)).unwrap(), next_id: 0,
            };
            let grip = GripperShared::default();
            let first = grip.request_open();
            let second = std::thread::scope(|scope| {
                let fake = scope.spawn(|| {
                    let mut read = |expected: Command| {
                        let mut frame = [0; HEADER];
                        peer.read_exact(&mut frame).unwrap();
                        let (cmd, id, size): (u16, u32, u32) = bincode::deserialize(&frame).unwrap();
                        assert_eq!(cmd, expected as u16);
                        peer.read_exact(&mut vec![0; size as usize - HEADER]).unwrap();
                        id
                    };
                    let move_id = read(Command::Move);
                    grip.cancel_open();
                    let stop_id = read(Command::Stop);
                    // Replacement arrives before either reply to the first move.
                    let next = grip.request_open();
                    let mut replies = [(Command::Stop, stop_id, 0_u16), (Command::Move, move_id, 2)];
                    if !stop_first { replies.reverse(); }
                    for (cmd, id, status) in replies {
                        let bytes = bincode::serialize(&(cmd, id, 12_u32, status)).unwrap();
                        peer.write_all(&bytes).unwrap();
                    }
                    next
                });
                assert!(!hand.open_while_held(&grip, first).unwrap());
                fake.join().unwrap()
            });
            assert_ne!(first, second);
            let reply = bincode::serialize(&(Command::Move, 3_u32, 12_u32, 0_u16)).unwrap();
            peer.write_all(&reply).unwrap();
            assert!(hand.open_while_held(&grip, second).unwrap());
        }
    }

    #[test]
    fn grasp_reply_distinguishes_unsuccessful_from_faults() {
        // Simulate Franka Hand replies on loopback, including a retry over
        // the same socket after the fingers closed without a confirmed grasp.
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let tcp = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut peer, _) = server.accept().unwrap();
        let mut hand = Hand {
            tcp, _udp: UdpSocket::bind(("127.0.0.1", 0)).unwrap(), next_id: 0,
        };
        let grip = GripperShared::default();
        let mut reply = |cmd: Command, id: u32, status: u16| {
            let bytes = bincode::serialize(&(cmd, id, 12_u32, status)).unwrap();
            peer.write_all(&bytes).unwrap();
        };
        reply(Command::Grasp, 1, 2);
        assert!(!hand.grasp(&grip).unwrap());
        let id = grip.request_open();
        reply(Command::Move, 2, 0);
        assert!(hand.open_while_held(&grip, id).unwrap());
        grip.cancel_open();
        reply(Command::Grasp, 3, 0);
        assert!(hand.grasp(&grip).unwrap());
        for (id, status) in [(4, 1), (5, 3), (6, 99)] {
            reply(Command::Grasp, id, status);
            assert!(hand.grasp(&grip).is_err());
        }
    }
}
