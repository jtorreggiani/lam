//! Blocking network services for single-threaded language hosts.
//! No VM or frontend dependencies. The handler runs on the caller's thread.
mod interruptible;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
    Request, Response,
};
use hyper_util::rt::TokioIo;
pub use interruptible::request_stream_interruptible;
use std::{
    cell::RefCell,
    convert::Infallible,
    io,
    net::{Ipv4Addr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    time::Duration,
};

pub const MAX_BODY: usize = 1024 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(10);

pub fn listen(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
}

pub fn datagram(port: u16) -> io::Result<UdpSocket> {
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, port))?;
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))?;
    Ok(s)
}

pub fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::AddrNotAvailable, "no address");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn split(s: TcpStream) -> io::Result<(TcpStream, TcpStream)> {
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))?;
    Ok((s.try_clone()?, s))
}

#[derive(Debug)]
pub struct Reply<B = Vec<u8>> {
    pub status: u16,
    pub content_type: String,
    pub body: B,
}
impl Reply {
    pub fn text(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            body: body.into(),
        }
    }
}

pub fn request(
    url: &str,
    post: Option<(&str, &[u8])>,
    headers: &[(String, String)],
    timeout: Duration,
) -> io::Result<Reply> {
    request_stream(url, post, headers, timeout)?.buffer()
}

/// The owned reader keeps its connection and request deadline until dropped.
pub struct ResponseBody(Box<dyn io::Read + Send>);

impl Reply<ResponseBody> {
    pub fn buffer(mut self) -> io::Result<Reply> {
        let mut body = Vec::new();
        io::Read::read_to_end(&mut self.body, &mut body)?;
        Ok(Reply {
            status: self.status,
            content_type: self.content_type,
            body,
        })
    }
}

impl std::fmt::Debug for ResponseBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResponseBody")
    }
}

impl io::Read for ResponseBody {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

pub fn request_stream(
    url: &str,
    post: Option<(&str, &[u8])>,
    headers: &[(String, String)],
    timeout: Duration,
) -> io::Result<Reply<ResponseBody>> {
    send(client(timeout)?, url, post, headers)
}

fn client(timeout: Duration) -> io::Result<ureq::Agent> {
    if std::time::Instant::now().checked_add(timeout).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "timeout out of range",
        ));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .build()
        .into();
    Ok(agent)
}

fn send(
    agent: ureq::Agent,
    url: &str,
    post: Option<(&str, &[u8])>,
    headers: &[(String, String)],
) -> io::Result<Reply<ResponseBody>> {
    let mut req = ureq::http::Request::builder().uri(url);
    for (k, v) in headers {
        if [
            "host",
            "content-length",
            "transfer-encoding",
            "connection",
            "expect",
            "upgrade",
        ]
        .iter()
        .any(|name| k.eq_ignore_ascii_case(name))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reserved HTTP header",
            ));
        }
        req = req.header(k, v);
    }
    let res = if let Some((kind, data)) = post {
        if !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            req = req.header("Content-Type", kind);
        }
        let req = req.method("POST").body(data).map_err(io::Error::other)?;
        agent.run(req)
    } else {
        agent.run(req.method("GET").body(()).map_err(io::Error::other)?)
    }
    .map_err(io::Error::other)?;
    let status = res.status().as_u16();
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = ResponseBody(Box::new(
        res.into_body()
            .into_with_config()
            .limit(MAX_BODY as u64)
            .reader(),
    ));
    Ok(Reply {
        status,
        content_type,
        body,
    })
}

pub struct IncomingRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub content_type: String,
    pub body: Bytes,
}

async fn respond(
    req: Request<Incoming>,
    handler: &RefCell<impl FnMut(IncomingRequest) -> Reply>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (head, body) = req.into_parts();
    let reply = match Limited::new(body, MAX_BODY).collect().await {
        Ok(data) => handler.borrow_mut()(IncomingRequest {
            method: head.method.as_str().to_ascii_lowercase(),
            path: head.uri.path().into(),
            query: head.uri.query().unwrap_or("").into(),
            content_type: head
                .headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .into(),
            body: data.to_bytes(),
        }),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => {
            Reply::text(413, "Payload too large")
        }
        Err(_) => Reply::text(400, "Invalid body"),
    };
    Ok(Response::builder()
        .status(reply.status)
        .header("Content-Type", reply.content_type)
        .body(Full::new(Bytes::from(reply.body)))
        .unwrap_or_else(|_| {
            let mut res = Response::new(Full::new(Bytes::new()));
            *res.status_mut() = hyper::StatusCode::INTERNAL_SERVER_ERROR;
            res
        }))
}

/// One HTTP/1 request per connection. Limit counts accepted connections,
/// including malformed or idle ones. The timeout bounds socket waits only.
/// Returning Err from the handler stops the loop and returns its exit value.
pub fn serve<E>(
    listener: TcpListener,
    limit: Option<usize>,
    mut callback: impl FnMut(IncomingRequest) -> Result<Reply, E>,
) -> io::Result<Option<E>> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(io::Error::other(
            "cannot nest a blocking server in an async runtime",
        ));
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let exit = std::cell::Cell::new(None);
    let handler = RefCell::new(|req| match callback(req) {
        Ok(reply) => reply,
        Err(e) => {
            exit.set(Some(e));
            Reply::text(503, "Server stopping")
        }
    });
    for stream in listener.incoming().take(limit.unwrap_or(usize::MAX)) {
        let stream = stream?;
        stream.set_nonblocking(true)?;
        rt.block_on(async {
            let io = TokioIo::new(tokio::net::TcpStream::from_std(stream)?);
            let service = service_fn(|req| respond(req, &handler));
            let mut server = http1::Builder::new();
            server.keep_alive(false);
            // Malformed messages, timeouts and disconnects affect only this client.
            let _ = tokio::time::timeout(TIMEOUT, server.serve_connection(io, service)).await;
            Ok::<_, io::Error>(())
        })?;
        if let Some(e) = exit.take() {
            return Ok(Some(e));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_headers_are_reserved() {
        for key in ["Host", "transfer-Encoding", "Content-Length"] {
            let headers = vec![(key.to_owned(), "ignored".to_owned())];
            let err = request("http://127.0.0.1/", None, &headers, TIMEOUT).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn http_transport_preserves_bytes_and_query() {
        let listener = listen(0).unwrap();
        let url = format!("http://{}/bytes?k=v", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            serve::<()>(listener, Some(1), |req| {
                assert_eq!(req.path, "/bytes");
                assert_eq!(req.query, "k=v");
                assert_eq!(req.method, "post");
                Ok(Reply {
                    status: 201,
                    body: req.body.to_vec(),
                    content_type: req.content_type,
                })
            })
            .unwrap();
        });
        let bytes = [0, 255, 1];
        let response = request(
            &url,
            Some(("application/octet-stream", &bytes)),
            &[],
            TIMEOUT,
        )
        .unwrap();
        assert_eq!(response.status, 201);
        assert_eq!(response.body, bytes);
        assert_eq!(response.content_type, "application/octet-stream");
        server.join().unwrap();
    }
}
