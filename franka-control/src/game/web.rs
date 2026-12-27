//! A loopback-only monitor. The live process has no HTTP command handler.
use super::{state::Frame, *};
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Mutex, TryLockError},
};

pub struct Monitor {
    latest: Mutex<Option<Frame>>,
    startup: Mutex<&'static str>,
    keys: Mutex<(Instant, u32)>,
    kind: &'static str,
    stopping: AtomicBool,
}

pub(super) struct Server {
    pub ui: Arc<Monitor>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.ui.stopping.store(true, Ordering::Release);
        if let Some(server) = self.thread.take() && server.join().is_err() {
            eprintln!("网页监测线程异常退出");
        }
    }
}

impl Monitor {
    fn listen(kind: &'static str, listener: TcpListener) -> io::Result<Server> {
        listener.set_nonblocking(true)?;
        let ui = Arc::new(Self {
            latest: Mutex::new(None),
            startup: Mutex::new(""),
            keys: Mutex::new((Instant::now(), 0)),
            kind,
            stopping: AtomicBool::new(false),
        });
        let server = ui.clone();
        let thread = thread::Builder::new().name("game-web".into()).spawn(move || {
            thread::scope(|clients| {
                let monitor = &*server;
                while !monitor.stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((conn, _)) => {
                            if let Err(e) = thread::Builder::new().spawn_scoped(clients, move || {
                                // A browser may close an SSE connection at any time.
                                let _ = monitor.handle(conn);
                            }) { eprintln!("无法创建网页连接线程: {e}"); }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            eprintln!("网页监测服务异常: {e}");
                            break;
                        }
                    }
                }
                monitor.stopping.store(true, Ordering::Release);
            });
        })?;
        Ok(Server { ui, thread: Some(thread) })
    }

    pub(super) fn serve(kind: &'static str) -> io::Result<Server> {
        let server = Self::listen(kind, TcpListener::bind("127.0.0.1:7317")?)?;
        println!("Franka · {kind}    http://127.0.0.1:7317/");
        #[cfg(windows)]
        if std::env::var("FRANKA_UI_OPEN").as_deref() == Ok("1") {
            if let Err(e) = std::process::Command::new("explorer.exe").arg("http://127.0.0.1:7317/").spawn() {
                eprintln!("无法自动打开网页，请访问上方地址: {e}");
            }
        }
        Ok(server)
    }

    pub fn startup_message(&self, message: &'static str) {
        *self.startup.lock().unwrap_or_else(|e| e.into_inner()) = message;
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn publish(&self, frame: Frame) {
        let mut slot = match self.latest.try_lock() {
            Ok(slot) => slot,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        *slot = Some(frame);
    }

    // Only after the realtime loop. Unlike intermediate telemetry the final
    // frame must survive contention with a client reading the previous frame.
    pub fn publish_final(&self, frame: Frame) {
        debug_assert!(frame.done);
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
    }

    pub fn demo_keys(&self) -> PadControls {
        let (time, bits) = *self.keys.lock().unwrap_or_else(|e| e.into_inner());
        if time.elapsed() > Duration::from_millis(450) {
            return PadControls::default();
        }
        let on = |i: u32| bits & (1u32 << i) != 0;
        let axis = |i: u32| f64::from(on(i));
        PadControls {
            lx: axis(3) - axis(2),
            ly: axis(1) - axis(0),
            a: on(19),
            b: on(5),
            y: on(6),
            x: on(7),
            ry: axis(4) - axis(18),
            lt: axis(8),
            rt: axis(9),
            lb: on(10),
            rb: on(11),
            dpleft: on(12),
            dpright: on(13),
            // Keep the keyboard protocol's original Enter, Backspace and R bits.
            start: on(16),
            back: on(17),
            ..Default::default()
        }
    }

    fn handle(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_millis(100)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        // Browsers may preconnect without sending a request. Check shutdown
        // while waiting, and apply the read budget to the complete header.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut buffer = [0; 8192];
        let mut used: usize = 0;
        let header = loop {
            if self.stopping.load(Ordering::Acquire) || Instant::now() >= deadline || used == buffer.len() {
                return Ok(());
            }
            let start = used.saturating_sub(3);
            match stream.read(&mut buffer[used..]) {
                Ok(0) => return Ok(()),
                Ok(n) => used += n,
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    | io::ErrorKind::Interrupted) => continue,
                Err(e) => return Err(e),
            }
            if let Some(end) = (start..used).find(|&i| {
                let rest = &buffer[i..used];
                rest.starts_with(b"\r\n\r\n") || rest.starts_with(b"\n\n")
            }) { break &buffer[..end]; }
        };
        let Ok(header) = std::str::from_utf8(header) else { return Ok(()); };
        let mut lines = header.lines();
        let request = lines.next().unwrap_or_default();
        let mut valid = false;
        let mut demo = false;
        for line in lines {
            valid |= line.eq_ignore_ascii_case("host: 127.0.0.1:7317");
            demo |= line.eq_ignore_ascii_case("origin: http://127.0.0.1:7317");
        }
        if !valid { return Ok(()); }
        let mut tokens = request.split_whitespace();
        let method = tokens.next().unwrap_or("");
        let path = tokens.next().unwrap_or("");
        let (typ, data) =
            match (method, path) {
                ("GET", "/") => ("text/html", include_str!("index.html")),
                ("GET", "/style.css") =>
                    ("text/css", include_str!("style.css")),
                ("GET", "/input.js") => ("text/javascript", include_str!("input.js")),
                ("GET", "/ui.js") =>
                    ("text/javascript", include_str!("ui.js")),
                ("GET", "/stream") => {
                    stream.set_nodelay(true)?;
                    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
                    writeln!(stream,"event: setup\ndata: {}\n",serde_json::json!({"kind":self.kind}))?;
                    let mut last = -1.;
                    let mut notice = "";
                    loop {
                        // On shutdown read the final snapshot before closing the stream.
                        let stopping = self.stopping.load(Ordering::Acquire);
                        let snapshot = *self.latest.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(f) = snapshot && (f.done || f.elapsed != last) {
                            last = f.elapsed;
                            writeln!(stream,"data: {}\n",serde_json::to_string(&f)?)?;
                            if f.done { return Ok(()); }
                        } else if stopping {
                            return Ok(());
                        } else if snapshot.is_none() {
                            last = -1.;
                            let message = *self.startup.lock().unwrap_or_else(|e| e.into_inner());
                            if message != notice {
                                notice = message;
                                writeln!(stream, "event: startup\ndata: {message}\n")?;
                            } else { write!(stream,": idle\n\n")?; }
                        } else { write!(stream,": idle\n\n")?; }
                        thread::sleep(Duration::from_millis(32));
                    }
                }
                ("POST", _) if
                    self.kind == "keyboard" && demo &&
                        let Some(mask) =
                            path.strip_prefix("/keys/").and_then(|s| s.parse().ok()) =>
                    {
                    *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = (Instant::now(), mask);
                    ("text/plain", "ok")
                }
                _ =>
                    return stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"),
            };
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {typ}; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{BufRead, BufReader}, net::SocketAddr};

    fn connect(kind: &'static str) -> (Server, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (Monitor::listen(kind, listener).unwrap(), addr)
    }

    fn post(addr: SocketAddr, mask: u32) -> String {
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(client, "POST /keys/{mask} HTTP/1.1\r\nHost: 127.0.0.1:7317\r\nOrigin: http://127.0.0.1:7317\r\n\r\n").unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn keyboard_h_maps_to_a_and_other_backends_remain_read_only() {
        let (server, addr) = connect("keyboard");
        assert!(post(addr, 1 << 19).starts_with("HTTP/1.1 200"));
        let home = server.ui.demo_keys();
        assert!(home.a && !home.b && !home.y && !home.start);
        assert_eq!([home.lx, home.ly, home.ry], [0.; 3]);
        post(addr, 1 << 18);
        let up = server.ui.demo_keys();
        assert!(!up.a && up.ry == -1.);
        post(addr, 0);
        assert_eq!(server.ui.demo_keys().ry, 0.);
        for kind in ["pad", "live"] {
            let (display, addr) = connect(kind);
            assert!(post(addr, 1 << 19).starts_with("HTTP/1.1 404"));
            assert!(!display.ui.demo_keys().a);
        }
    }

    #[test]
    fn incomplete_header_never_publishes_a_keyboard_command() {
        let (server, addr) = connect("keyboard");
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(client, "POST /keys/524288 HTTP/1.1\r\nHost: 127.0.0.1:7317\r\nOrigin: http://127.0.0.1:7317\r\n").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.is_empty());
        assert!(!server.ui.demo_keys().a);
    }

    #[test]
    fn final_reason_is_flushed_even_when_time_did_not_advance() {
        let (server, addr) = connect("keyboard");
        let mut demo = DemoRound::new();
        let idle = PadControls::default();
        let first = demo.tick(idle, true, false, None, Instant::now());
        server.ui.publish(first);
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(client, "GET /stream HTTP/1.1\r\nHost: 127.0.0.1:7317\r\n\r\n").unwrap();
        let mut reader = BufReader::new(client);
        let mut line = String::new();
        while !line.contains("\"done\":false") {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
        }
        let mut end = demo.tick(idle, true, true, None, Instant::now());
        end.elapsed = first.elapsed;
        server.ui.publish_final(end);
        drop(server);
        let mut remaining = String::new();
        reader.read_to_string(&mut remaining).unwrap();
        assert_eq!(remaining.matches("\"done\":true").count(), 1);
        assert!(remaining.contains(end.reason));
    }

    #[test]
    fn shutdown_closes_the_stream_and_releases_the_listener() {
        let (server, addr) = connect("keyboard");
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(client, "GET /stream HTTP/1.1\r\nHost: 127.0.0.1:7317\r\n\r\n").unwrap();
        let mut reader = BufReader::new(client);
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        assert!(header.contains("200 OK"));
        drop(server);
        let mut remaining = String::new();
        reader.read_to_string(&mut remaining).unwrap();
        assert!(remaining.contains("event: setup"));
        drop(reader);
        assert!(TcpListener::bind(addr).is_ok());
    }
}
