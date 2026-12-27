//! A socket whose read timeouts OpenSSL can survive.

use std::io::{self, Read, Write};

/// Windows reports a read timeout as `TimedOut`, macOS and Linux as `WouldBlock`. The openssl crate
/// only calls `WouldBlock` retryable, and OpenSSL 4 ends the connection after anything else.
#[derive(Debug)]
pub struct Patient<S>(pub S);

fn retry<T>(result: io::Result<T>) -> io::Result<T> {
    result.map_err(|e| if e.kind() == io::ErrorKind::TimedOut { io::ErrorKind::WouldBlock.into() } else { e })
}

impl<S: Read> Read for Patient<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        retry(self.0.read(buf))
    }
}

impl<S: Write> Write for Patient<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        retry(self.0.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
