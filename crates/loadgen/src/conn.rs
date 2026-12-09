use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub struct Conn {
    stream: TcpStream,
    buf: Vec<u8>,
    start: usize,
    end: usize,
}

pub struct Response {
    pub status: u16,
    pub keep_alive: bool,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

impl Conn {
    pub fn connect(addr: SocketAddr, timeout: Duration) -> io::Result<Conn> {
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Conn { stream, buf: vec![0; 64 * 1024], start: 0, end: 0 })
    }

    pub fn send(&mut self, data: &[u8]) -> io::Result<()> {
        self.stream.write_all(data)
    }

    fn fill(&mut self) -> io::Result<()> {
        if self.start == self.end {
            self.start = 0;
            self.end = 0;
        }
        if self.end == self.buf.len() {
            if self.start > 0 {
                self.buf.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            } else {
                let n = self.buf.len() * 2;
                self.buf.resize(n, 0);
            }
        }
        let n = self.stream.read(&mut self.buf[self.end..])?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed"));
        }
        self.end += n;
        Ok(())
    }

    fn read_line(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if let Some(i) = find(&self.buf[self.start..self.end], b"\r\n") {
                let line = self.buf[self.start..self.start + i].to_vec();
                self.start += i + 2;
                return Ok(line);
            }
            self.fill()?;
        }
    }

    fn skip(&mut self, mut n: usize) -> io::Result<()> {
        while n > 0 {
            if self.start == self.end {
                self.fill()?;
            }
            let take = n.min(self.end - self.start);
            self.start += take;
            n -= take;
        }
        Ok(())
    }

    fn skip_to_eof(&mut self) -> io::Result<()> {
        loop {
            self.start = self.end;
            match self.fill() {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }

    fn skip_chunked(&mut self) -> io::Result<()> {
        loop {
            let line = self.read_line()?;
            let text = std::str::from_utf8(&line).map_err(|_| bad("chunk size"))?;
            let hex = text.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| bad("chunk size"))?;
            if size == 0 {
                loop {
                    if self.read_line()?.is_empty() {
                        return Ok(());
                    }
                }
            }
            self.skip(size + 2)?;
        }
    }

    pub fn read_response(&mut self, head_only: bool) -> io::Result<Response> {
        let head_len = loop {
            if let Some(i) = find(&self.buf[self.start..self.end], b"\r\n\r\n") {
                break i;
            }
            self.fill()?;
        };
        let head = String::from_utf8_lossy(&self.buf[self.start..self.start + head_len]).into_owned();
        self.start += head_len + 4;
        let mut lines = head.split("\r\n");
        let status_line = lines.next().ok_or_else(|| bad("status line"))?;
        let mut parts = status_line.split_whitespace();
        let version = parts.next().ok_or_else(|| bad("status line"))?;
        let status: u16 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("status code"))?;
        let mut keep_alive = version != "HTTP/1.0";
        let mut content_length: Option<usize> = None;
        let mut chunked = false;
        for line in lines {
            let Some((name, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.parse().ok();
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.to_ascii_lowercase().contains("chunked");
            } else if name.eq_ignore_ascii_case("connection") {
                let v = value.to_ascii_lowercase();
                if v.contains("close") {
                    keep_alive = false;
                } else if v.contains("keep-alive") {
                    keep_alive = true;
                }
            }
        }
        let bodyless = head_only || status < 200 || status == 204 || status == 304;
        if !bodyless {
            if chunked {
                self.skip_chunked()?;
            } else if let Some(n) = content_length {
                self.skip(n)?;
            } else {
                self.skip_to_eof()?;
                keep_alive = false;
            }
        }
        Ok(Response { status, keep_alive })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve(payload: &'static [u8]) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut tmp = [0u8; 1024];
            let _ = s.read(&mut tmp);
            s.write_all(payload).unwrap();
            thread::sleep(Duration::from_millis(200));
        });
        addr
    }

    #[test]
    fn content_length_pipelined() {
        let addr = serve(
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcHTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n",
        );
        let mut c = Conn::connect(addr, Duration::from_secs(2)).unwrap();
        c.send(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let a = c.read_response(false).unwrap();
        let b = c.read_response(false).unwrap();
        assert_eq!((a.status, b.status), (200, 404));
        assert!(a.keep_alive && b.keep_alive);
    }

    #[test]
    fn chunked_then_close() {
        let addr = serve(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n4;x=1\r\ndefg\r\n0\r\nTrailer: v\r\n\r\nHTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 1\r\n\r\nz",
        );
        let mut c = Conn::connect(addr, Duration::from_secs(2)).unwrap();
        c.send(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let a = c.read_response(false).unwrap();
        let b = c.read_response(false).unwrap();
        assert!(a.keep_alive);
        assert!(!b.keep_alive);
    }
}
