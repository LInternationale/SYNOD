//! A single outstanding local request on its own session connection.
use super::{Client, Reply, Request, checked, write};
use std::io::{self, BufRead};

pub(crate) struct PendingReply {
    client: Client,
    bytes: Vec<u8>,
}

impl Client {
    pub(crate) fn submit(mut self, request: Request) -> io::Result<PendingReply> {
        write(self.0.get_mut(), &request)?;
        self.0.get_ref().set_nonblocking(true)?;
        Ok(PendingReply {
            client: self,
            bytes: Vec::new(),
        })
    }
}

impl PendingReply {
    pub(crate) fn try_receive(&mut self) -> io::Result<Option<Reply>> {
        // read_until retains partial bytes on WouldBlock, including split UTF-8.
        let result = self.client.0.read_until(b'\n', &mut self.bytes);
        self.decode(result)
    }

    fn decode(&self, result: io::Result<usize>) -> io::Result<Option<Reply>> {
        match result {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
            Ok(_) if self.bytes.last() == Some(&b'\n') => {
                checked(serde_json::from_slice(&self.bytes)?).map(Some)
            }
            Ok(_) => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Write};
    use std::os::unix::net::UnixStream;

    fn pair() -> io::Result<(PendingReply, UnixStream)> {
        let (client, host) = UnixStream::pair()?;
        let pending = Client(BufReader::new(client)).submit(Request::Theme)?;
        let mut host = BufReader::new(host);
        assert!(matches!(super::super::read(&mut host)?, Request::Theme));
        Ok((pending, host.into_inner()))
    }

    #[test]
    fn preserves_partial_frames_without_waiting_for_the_writer() -> io::Result<()> {
        let (mut pending, mut host) = pair()?;
        assert!(pending.try_receive()?.is_none());
        let frame = b"{\"Color\":[80,90,100]}\n";
        for byte in &frame[..frame.len() - 1] {
            host.write_all(&[*byte])?;
            assert!(pending.try_receive()?.is_none());
        }
        host.write_all(b"\n")?;
        assert!(matches!(
            pending.try_receive()?,
            Some(Reply::Color([80, 90, 100]))
        ));
        Ok(())
    }

    #[test]
    fn rejects_eof_corrupt_frames_and_remote_errors() -> io::Result<()> {
        let (pending, _host) = pair()?;
        let reset = io::ErrorKind::ConnectionReset;
        assert_eq!(
            pending.decode(Err(reset.into())).err().map(|e| e.kind()),
            Some(reset)
        );
        for (bytes, expected) in [
            (b"".as_slice(), io::ErrorKind::UnexpectedEof),
            (b"\"Ready\"", io::ErrorKind::UnexpectedEof),
            (b"bad\n", io::ErrorKind::InvalidData),
            (b"{\"Failure\":\"failed\"}\n", io::ErrorKind::Other),
        ] {
            let (mut pending, mut host) = pair()?;
            host.write_all(bytes)?;
            host.shutdown(std::net::Shutdown::Write)?;
            assert_eq!(
                pending.try_receive().err().map(|e| e.kind()),
                Some(expected)
            );
        }
        Ok(())
    }
}
