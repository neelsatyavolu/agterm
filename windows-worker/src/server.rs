//! The listener: each connection is TLS with the pairing PSK, then `auth`, then one `exec`.
//! The secret is read from `worker.json` for every connection, so `new-code` takes effect for
//! the next connection without a restart.

use crate::{
    config, crypto,
    exec::{self, Event, Failure, Running},
    patient::Patient,
    tabs::{self, Attached, Tabs},
    wire::{self, Decoder, Message},
};
use serde_json::{json, Value};
use openssl::ssl::{Ssl, SslContext, SslMethod, SslStream, SslVerifyMode, SslVersion};
use std::{
    error::Error,
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        mpsc::{channel, sync_channel, RecvTimeoutError, Sender, SyncSender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
pub const CIPHERS: &str = "PSK-AES128-GCM-SHA256:@SECLEVEL=0";

pub struct Server {
    /// Where `worker.json` is.
    pub dir: PathBuf,
    /// This program, for built-ins.
    pub exe: PathBuf,
    /// The tabs a Mac may show, if this program has any.
    pub tabs: Option<Arc<dyn Tabs>>,
}

/// Listens on IPv6 and IPv4 at the configured port; runs until killed.
pub fn run(tabs: Option<Arc<dyn Tabs>>) -> Result<(), String> {
    let dir = config::dir();
    let config = config::load_or_create(&dir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let server = Arc::new(Server { dir, exe, tabs });
    // On macOS and Linux `[::]` takes IPv4 too and the second bind fails, which is fine.
    // Tests listen on this computer only, so Windows doesn't ask about its firewall.
    let hosts: &[&str] = if std::env::var_os("AGTERM_WORKER_LOOPBACK").is_some() { &["127.0.0.1"] } else { &["[::]", "0.0.0.0"] };
    let listeners: Vec<TcpListener> = hosts
        .iter()
        .filter_map(|host| TcpListener::bind(format!("{host}:{}", config.port)).ok())
        .collect();
    if listeners.is_empty() {
        return Err(format!("port {} is in use; is agterm-worker already running?", config.port));
    }
    let threads: Vec<_> = listeners
        .into_iter()
        .map(|listener| {
            let server = server.clone();
            thread::spawn(move || serve(listener, server))
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}

/// Serves connections from `listener` until it fails.
pub fn serve(listener: TcpListener, server: Arc<Server>) -> io::Result<()> {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let server = server.clone();
                thread::spawn(move || {
                    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                    if let Err(e) = handle(stream, &server) {
                        eprintln!("agterm-worker: {peer}: {e}");
                    }
                });
            }
            Err(e) => eprintln!("agterm-worker: accept failed: {e}"),
        }
    }
    Ok(())
}

/// A TLS 1.2 server context that accepts only the pairing's PSK, as `MacLink` offers it.
pub fn context(secret: &str) -> Result<SslContext, openssl::error::ErrorStack> {
    let psk = crypto::psk(secret);
    let mut builder = SslContext::builder(SslMethod::tls_server())?;
    builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;
    builder.set_max_proto_version(Some(SslVersion::TLS1_2))?;
    builder.set_cipher_list(CIPHERS)?;
    builder.set_verify(SslVerifyMode::NONE);
    builder.set_psk_server_callback(move |_ssl, identity, out| {
        if identity != Some(crypto::PSK_IDENTITY.as_bytes()) || out.len() < psk.len() {
            return Ok(0);
        }
        out[..psk.len()].copy_from_slice(&psk);
        Ok(psk.len())
    });
    Ok(builder.build())
}

fn handle(tcp: TcpStream, server: &Server) -> Result<(), Box<dyn Error>> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(AUTH_TIMEOUT))?;
    let config = config::load(&server.dir)?;
    let context = context(&config.secret)?;
    let ssl = Ssl::new(&context)?;
    let stream = ssl.accept(Patient(tcp)).map_err(|e| format!("handshake failed (wrong pairing code?): {e}"))?;
    stream.get_ref().0.set_read_timeout(None)?;
    Connection { stream, token: crypto::token(&config.secret), exe: server.exe.clone(), tabs: server.tabs.clone() }.run()
}

/// Says when the socket has something to read, without taking it, so an idle connection costs
/// nothing. After each `Readable` it waits for `again`.
struct Watch {
    socket: TcpStream,
    again: Sender<()>,
}

impl Watch {
    fn start(socket: TcpStream, events: SyncSender<Event>) -> io::Result<Watch> {
        let (again, told) = channel();
        let watched = socket.try_clone()?;
        thread::spawn(move || loop {
            let more = match watched.peek(&mut [0]) {
                Ok(n) => n > 0,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => false,
            };
            if events.send(Event::Readable).is_err() || !more || told.recv().is_err() {
                return;
            }
        });
        Ok(Watch { socket, again })
    }

    fn again(&self) {
        let _ = self.again.send(());
    }
}

impl Drop for Watch {
    /// Ends its thread, which may be waiting on the socket.
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

struct Connection {
    stream: SslStream<Patient<TcpStream>>,
    token: String,
    exe: PathBuf,
    tabs: Option<Arc<dyn Tabs>>,
}

impl Connection {
    fn run(mut self) -> Result<(), Box<dyn Error>> {
        let started = Instant::now();
        let mut decoder = Decoder::default();
        let mut authed = false;
        let (events_tx, events) = sync_channel::<Event>(16);
        let watch = Watch::start(self.stream.get_ref().0.try_clone()?, events_tx.clone())?;
        let mut running: Option<Running> = None;
        let mut shown: Option<Box<dyn Attached>> = None;
        loop {
            // Asleep until there is something to pass on, either way.
            let event = if authed {
                events.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                events.recv_timeout(AUTH_TIMEOUT.saturating_sub(started.elapsed()))
            };
            match event {
                Ok(Event::Message(message)) => {
                    self.send(&message)?;
                    continue;
                }
                Ok(Event::Exit(status)) => {
                    self.send(&Message::Exited(status))?;
                    let _ = self.stream.shutdown();
                    return Ok(());
                }
                Ok(Event::Readable) => {
                    if !self.read_into(&mut decoder)? {
                        return Ok(()); // the Mac hung up; dropping `running` stops the command
                    }
                    watch.again();
                }
                Err(_) => return self.refuse(),
            }
            while let Some(message) = decoder.next_message()? {
                match message {
                    Message::Auth(token) if !authed => {
                        if !crypto::same(token.as_bytes(), self.token.as_bytes()) {
                            return self.refuse();
                        }
                        authed = true;
                    }
                    _ if !authed => return self.refuse(),
                    Message::Exec(argv) if running.is_none() => match self.start(&argv, events_tx.clone()) {
                        Ok(started) => running = Some(started),
                        Err(failure) => {
                            match failure {
                                Failure::Refused(text) => self.send(&Message::Error(text))?,
                                Failure::Exit(text, status) => {
                                    self.send(&Message::Stderr(text.into_bytes()))?;
                                    self.send(&Message::Exited(status))?;
                                }
                            }
                            let _ = self.stream.shutdown();
                            return Ok(());
                        }
                    },
                    Message::Input(bytes) => {
                        if let Some(running) = &running {
                            running.input(bytes);
                        } else if let Some(shown) = &shown {
                            shown.input(bytes);
                        }
                    }
                    Message::Hello(_) => {
                        if let Some(tabs) = &self.tabs {
                            self.send(&Message::Hello(json!({"version": tabs::PROTOCOL, "build": tabs.build()})))?;
                        }
                    }
                    Message::Call(call) => self.answer(call, events_tx.clone()),
                    Message::Attach(id) if running.is_none() && shown.is_none() => {
                        let Some(tabs) = self.tabs.clone() else { continue };
                        // Its output waits in `events` until the details have gone out.
                        match tabs.attach(&id, events_tx.clone()) {
                            Ok((info, tab)) => {
                                self.send(&Message::Attached(info))?;
                                shown = Some(tab);
                            }
                            Err(why) => self.send(&Message::Error(why))?,
                        }
                    }
                    Message::Resize(size) => {
                        if let Some(shown) = &shown {
                            shown.resize(&size);
                        }
                    }
                    Message::Kill => {
                        if let Some(shown) = &shown {
                            shown.end();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn start(&self, argv: &[String], events: SyncSender<Event>) -> Result<Running, Failure> {
        let cmd = exec::command(argv, &self.exe)?;
        Running::start(cmd, events).map_err(|e| Failure::Refused(format!("exec failed: {e}")))
    }

    /// Everything that has arrived; false once the Mac has hung up. The socket doesn't block only
    /// in here, while `Watch` is waiting to be told to look again.
    fn read_into(&mut self, decoder: &mut Decoder) -> Result<bool, Box<dyn Error>> {
        self.stream.get_ref().0.set_nonblocking(true)?;
        let mut buf = [0u8; 16 * 1024];
        let open = loop {
            match self.stream.read(&mut buf) {
                Ok(0) => break false,
                Ok(n) => decoder.push(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break true,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        };
        self.stream.get_ref().0.set_nonblocking(false)?;
        Ok(open)
    }

    /// On its own thread: opening a tab waits for agterm's window.
    fn answer(&self, call: Value, events: SyncSender<Event>) {
        let Some(tabs) = self.tabs.clone() else { return };
        thread::spawn(move || {
            let params = call["params"].as_object().cloned().unwrap_or_default();
            let reply = match tabs.call(call["method"].as_str().unwrap_or(""), &params) {
                Ok(result) => json!({"id": call["id"], "result": result}),
                Err(error) => json!({"id": call["id"], "error": error}),
            };
            let _ = events.send(Event::Message(Message::Reply(reply)));
        });
    }

    fn send(&mut self, message: &Message) -> io::Result<()> {
        self.stream.write_all(&wire::encode(message))
    }

    fn refuse(&mut self) -> Result<(), Box<dyn Error>> {
        self.send(&Message::Error("unauthorized".into()))?;
        let _ = self.stream.shutdown();
        Ok(())
    }
}
