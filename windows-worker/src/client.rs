//! The sending side of the link: runs a command on a paired computer (a PC's agterm-worker or a
//! Mac's worker), as the Mac app's `MacHost` and `MacLink` do.

use crate::{
    config::Pairing,
    crypto,
    patient::Patient,
    server::CIPHERS,
    wire::{encode, Decoder, Message},
};
use openssl::ssl::{Ssl, SslContext, SslMethod, SslStream, SslVerifyMode, SslVersion};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a read waits once everything is sent.
const WAIT: Duration = Duration::from_millis(500);
const CHUNK: usize = 64 * 1024;

/// What the command prints, as it comes.
pub enum Output<'a> {
    Out(&'a [u8]),
    Err(&'a [u8]),
}

/// One command running there. Dropping it stops the command.
pub struct Call<'a> {
    stream: SslStream<Patient<TcpStream>>,
    decoder: Decoder,
    sink: Box<dyn FnMut(Output) -> io::Result<()> + 'a>,
    status: Option<i32>,
}

fn context(secret: &str) -> Result<SslContext, openssl::error::ErrorStack> {
    let psk = crypto::psk(secret);
    let mut builder = SslContext::builder(SslMethod::tls_client())?;
    builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;
    builder.set_max_proto_version(Some(SslVersion::TLS1_2))?;
    builder.set_cipher_list(CIPHERS)?;
    // The pre-shared key proves both sides; there is no certificate.
    builder.set_verify(SslVerifyMode::NONE);
    builder.set_psk_client_callback(move |_ssl, _hint, identity, out| {
        let id = crypto::PSK_IDENTITY.as_bytes();
        if identity.len() <= id.len() || out.len() < psk.len() {
            return Ok(0);
        }
        identity[..id.len()].copy_from_slice(id);
        identity[id.len()] = 0;
        out[..psk.len()].copy_from_slice(&psk);
        Ok(psk.len())
    });
    Ok(builder.build())
}

fn dial(pairing: &Pairing) -> Result<TcpStream, String> {
    let hosts = std::iter::once(&pairing.host).chain(&pairing.addresses);
    let mut problem = format!("{} isn't on this network", pairing.host);
    for host in hosts {
        let found: Vec<SocketAddr> = match (host.as_str(), pairing.port).to_socket_addrs() {
            Ok(found) => found.collect(),
            Err(_) => continue,
        };
        for address in found {
            match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(tcp) => return Ok(tcp),
                Err(e) if e.kind() == io::ErrorKind::TimedOut => problem = format!("no answer in {} s", CONNECT_TIMEOUT.as_secs()),
                Err(e) => problem = e.to_string(),
            }
        }
    }
    Err(problem)
}

fn waiting(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted)
}

impl<'a> Call<'a> {
    pub fn start(pairing: &Pairing, argv: &[String], sink: impl FnMut(Output) -> io::Result<()> + 'a) -> Result<Call<'a>, String> {
        let tcp = dial(pairing)?;
        let text = |e: io::Error| e.to_string();
        tcp.set_nodelay(true).map_err(text)?;
        tcp.set_read_timeout(Some(CONNECT_TIMEOUT)).map_err(text)?;
        let ssl = context(&pairing.secret).and_then(|c| Ssl::new(&c)).map_err(|e| e.to_string())?;
        let stream = ssl.connect(Patient(tcp)).map_err(|_| "it refused the connection; its pairing code may have changed, so pair again".to_string())?;
        let mut call = Call { stream, decoder: Decoder::default(), sink: Box::new(sink), status: None };
        for message in [Message::Auth(crypto::token(&pairing.secret)), Message::Exec(argv.to_vec())] {
            call.stream.write_all(&encode(&message)).map_err(text)?;
        }
        Ok(call)
    }

    /// Reads what has already arrived, so replies never pile up unread while sending. Without a
    /// timeout: Windows rounds a short one up, which took 0.1 s for every piece sent.
    fn drain(&mut self) -> io::Result<()> {
        self.stream.get_ref().0.set_nonblocking(true)?;
        let read = (|| {
            while self.status.is_none() && self.take()? {}
            Ok(())
        })();
        self.stream.get_ref().0.set_nonblocking(false)?;
        read
    }

    /// Reads what has arrived; false when nothing had.
    fn take(&mut self) -> io::Result<bool> {
        let mut buffer = [0; CHUNK];
        let n = match self.stream.read(&mut buffer) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "lost the connection; the command was stopped there")),
            Ok(n) => n,
            Err(e) if waiting(&e) => return Ok(false),
            Err(e) => return Err(e),
        };
        self.decoder.push(&buffer[..n]);
        while let Some(message) = self.decoder.next_message().map_err(io::Error::other)? {
            match message {
                Message::Output(bytes) => (self.sink)(Output::Out(&bytes))?,
                Message::Stderr(bytes) => (self.sink)(Output::Err(&bytes))?,
                Message::Exited(status) => self.status = Some(status),
                Message::Error(text) if text == "unauthorized" => return Err(io::Error::other("it has a new pairing code; pair again")),
                Message::Error(text) => return Err(io::Error::other(text)),
                _ => {}
            }
            if self.status.is_some() {
                break;
            }
        }
        Ok(true)
    }

    /// Ends the command's input and waits for it to finish; its exit status.
    pub fn finish(mut self) -> Result<i32, String> {
        let text = |e: io::Error| e.to_string();
        if self.status.is_none() {
            self.stream.write_all(&encode(&Message::Input(Vec::new()))).map_err(text)?;
            self.stream.get_ref().0.set_read_timeout(Some(WAIT)).map_err(text)?;
        }
        while self.status.is_none() {
            self.take().map_err(text)?;
        }
        Ok(self.status.unwrap_or(255))
    }
}

/// The command's input.
impl Write for Call<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0); // an empty frame would end the input
        }
        // It may stop reading early (tar does, at the archive's end); `finish` says how it went.
        if self.status.is_some() {
            return Ok(data.len());
        }
        let piece = &data[..data.len().min(CHUNK)];
        self.stream.write_all(&encode(&Message::Input(piece.to_vec())))?;
        self.drain()?;
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs `argv` with `input`, collecting what it prints: status, stdout, stderr.
pub fn run(pairing: &Pairing, argv: &[String], input: &[u8]) -> Result<(i32, Vec<u8>, String), String> {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let mut call = Call::start(pairing, argv, |o| {
        match o {
            Output::Out(b) => out.extend_from_slice(b),
            Output::Err(b) => err.extend_from_slice(b),
        }
        Ok(())
    })?;
    call.write_all(input).map_err(|e| e.to_string())?;
    let status = call.finish().map_err(|e| format!("{e} (after {} s)", started.elapsed().as_secs()))?;
    Ok((status, out, String::from_utf8_lossy(&err).into_owned()))
}
