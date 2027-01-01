//! Blocking HTTP with cooperative cancellation, including before headers
//! and between response chunks. The caller alone runs the interrupt probe.
use super::{Reply, ResponseBody};
use std::{
    io::{self, Read},
    sync::mpsc::{sync_channel, Receiver, RecvTimeoutError},
    time::Duration,
};

struct Body {
    agent: ureq::Agent,
    cancelled: Box<dyn Fn() -> bool + Send>,
    chunks: Receiver<io::Result<Vec<u8>>>,
    current: io::Cursor<Vec<u8>>,
    eof: bool,
}

impl Body {
    fn wait<T>(&self, rx: &Receiver<io::Result<T>>) -> io::Result<T> {
        loop {
            if (self.cancelled)() {
                return Err(io::Error::other("request cancelled"));
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::other("HTTP worker stopped"))
                }
            }
        }
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        // Wake blocked socket I/O even if the consumer stopped at [DONE].
        // A pending DNS lookup or connect can finish in the worker, but
        // shutdown prevents the connection from sending a new request.
        self.agent.clone().shutdown();
    }
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.eof
            && !buf.is_empty()
            && self.current.position() == self.current.get_ref().len() as u64
        {
            let bytes = self.wait(&self.chunks)?;
            self.eof = bytes.is_empty();
            self.current = io::Cursor::new(bytes);
        }
        self.current.read(buf)
    }
}

/// Like request_stream, but poll for cancellation while the transport waits.
/// Only interactive callers pay for a worker and a bounded read-ahead queue.
pub fn request_stream_interruptible(
    url: &str,
    post: Option<(&str, &[u8])>,
    headers: &[(String, String)],
    timeout: Duration,
    cancelled: impl Fn() -> bool + Send + 'static,
) -> io::Result<Reply<ResponseBody>> {
    if cancelled() {
        return Err(io::Error::other("request cancelled"));
    }
    let agent = super::client(timeout)?;
    let (head_tx, head) = sync_channel(1);
    let (tx, chunks) = sync_channel(1);
    let body = Body {
        agent: agent.clone(),
        cancelled: Box::new(cancelled),
        chunks,
        current: io::Cursor::new(Vec::new()),
        eof: false,
    };
    let url = url.to_owned();
    let post = post.map(|(kind, data)| (kind.to_owned(), data.to_owned()));
    let headers = headers.to_vec();
    std::thread::Builder::new()
        .name("lam-http".into())
        .spawn(move || {
            let post = post.as_ref().map(|(k, data)| (k.as_str(), data.as_slice()));
            let mut reply = match super::send(agent, &url, post, &headers) {
                Ok(reply) => reply,
                Err(e) => {
                    let _ = head_tx.send(Err(e));
                    return;
                }
            };
            if head_tx
                .send(Ok((reply.status, reply.content_type)))
                .is_err()
            {
                return;
            }
            let mut buf = [0; 8192];
            loop {
                let chunk = reply.body.read(&mut buf).map(|n| buf[..n].to_vec());
                let done = !matches!(&chunk, Ok(data) if !data.is_empty());
                if tx.send(chunk).is_err() || done {
                    break;
                }
            }
        })?;
    let (status, content_type) = body.wait(&head)?;
    Ok(Reply {
        status,
        content_type,
        body: ResponseBody(Box::new(body)),
    })
}
