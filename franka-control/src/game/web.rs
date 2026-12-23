//! A loopback-only monitor. The live process has no HTTP command handler.
use super::{state::Frame, *};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::Mutex,
};

pub struct Monitor {
    latest: Mutex<Option<Frame>>,
    startup: Mutex<&'static str>,
    keys: Mutex<(Instant, u32)>,
    kind: &'static str,
}

impl Monitor {
    pub fn serve(kind: &'static str) -> io::Result<Arc<Self>> {
        let listener = TcpListener::bind("127.0.0.1:7317")?;
        let ui = Arc::new(Self {
            latest: Mutex::new(None),
            startup: Mutex::new(""),
            keys: Mutex::new((Instant::now(), 0)),
            kind,
        });
        let server = ui.clone();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let ui = server.clone();
                thread::spawn(move || { let _ = ui.handle(conn); });
            }
        });
        println!("Franka · {kind}    http://127.0.0.1:7317/");
        // The Windows launcher requests a browser only after bind succeeds.
        #[cfg(windows)]
        if std::env::var("FRANKA_UI_OPEN").as_deref() == Ok("1") {
            let _ =
                std::process::Command::new("explorer.exe").arg("http://127.0.0.1:7317/").spawn();
        }
        Ok(ui)
    }

    pub fn startup_message(&self, message: &'static str) {
        *self.startup.lock().unwrap() = message;
        *self.latest.lock().unwrap() = None;
    }

    pub fn publish(&self, frame: Frame) {
        if let Ok(mut f) = self.latest.try_lock() { *f = Some(frame); }
    }

    // Called only after control ends. Give the stream two refreshes to show
    // the final reason before the CLI closes all client sockets.
    pub fn finish(&self) {
        thread::sleep(Duration::from_millis(75));
    }

    pub fn demo_keys(&self) -> PadControls {
        let (time, bits) = *self.keys.lock().unwrap();
        if time.elapsed() > Duration::from_millis(450) {
            return PadControls::default();
        }
        let on = |i: u32| bits & (1u32 << i) != 0;
        let axis = |i: u32| f64::from(on(i));
        PadControls {
            lx: axis(3) - axis(2),
            ly: axis(1) - axis(0),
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
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut lines = BufReader::new((&stream).take(8192)).lines();
        let request = lines.next().transpose()?.unwrap_or_default();
        let mut valid = false;
        let mut demo = false;
        for line in lines {
            let h = line?.to_ascii_lowercase();
            if h.is_empty() { break; }
            valid |= h == "host: 127.0.0.1:7317";
            demo |= h == "origin: http://127.0.0.1:7317";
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
                        let snapshot = *self.latest.lock().unwrap();
                        if let Some(f) = snapshot && f.elapsed != last {
                            last = f.elapsed;
                            writeln!(stream,"data: {}\n",serde_json::to_string(&f)?)?;
                        } else if snapshot.is_none() {
                            last = -1.;
                            let message = *self.startup.lock().unwrap();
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
                    *self.keys.lock().unwrap() = (Instant::now(), mask);
                    ("text/plain", "ok")
                }
                _ =>
                    return stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"),
            };
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {typ}; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len())
    }
}
