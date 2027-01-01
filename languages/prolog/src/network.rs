//! Prolog HTTP conventions over the optional language-independent transport.
use crate::{
    cleanup,
    json::{self, atom},
    library::{domain_error, error, instantiation, type_error, LibraryExt},
    machine::{error_handling::MachineError, term::Term},
    streams::{helpers::make_list, StreamsExt},
    Machine,
};
use lam_net::{IncomingRequest, Reply};
use std::time::Duration;

pub(crate) type Result<T> = std::result::Result<T, MachineError>;

pub(crate) fn supported(name: &str, n: usize) -> bool {
    matches!(
        (name, n),
        ("http_get", 3)
            | ("http_credential", 1)
            | ("http_post", 4)
            | ("http_server", 1)
            | ("tcp_connect", 3 | 4)
            | ("tcp_listen" | "udp_open", 2)
            | ("tcp_accept" | "udp_send" | "udp_receive", 3)
            | ("socket_close", 1)
    )
}

pub(crate) fn net_error(e: std::io::Error) -> MachineError {
    error(Term::compound(
        "network_error",
        vec![Term::str(e.to_string())],
    ))
}

pub(crate) fn port(m: &Machine, t: &Term) -> Result<u16> {
    match m.uf.resolve_ref(t) {
        Term::Const(n) => u16::try_from(*n).map_err(|_| domain_error("port", t)),
        Term::Var(_) => Err(instantiation()),
        t => Err(type_error("integer", t)),
    }
}
fn number(m: &Machine, t: &Term) -> Result<usize> {
    match m.uf.resolve_ref(t) {
        Term::Const(n) if *n > 0 => Ok(*n as usize),
        Term::Const(_) => Err(domain_error("positive_integer", t)),
        Term::Var(_) => Err(instantiation()),
        t => Err(type_error("integer", t)),
    }
}
fn option(m: &Machine, t: &Term) -> Result<(String, Term)> {
    match m.uf.resolve_ref(t) {
        Term::Compound(f, a) if a.len() == 1 => Ok((f.to_string(), a[0].clone())),
        Term::Var(_) => Err(instantiation()),
        t => Err(domain_error("http_option", t)),
    }
}
fn media_type(ct: &str) -> String {
    ct.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}
fn json_type(ct: &str) -> bool {
    let mime = media_type(ct);
    mime == "application/json" || mime.ends_with("+json")
}
fn body(m: &Machine, t: &Term) -> Result<(&'static str, String)> {
    match m.uf.resolve_ref(t) {
        Term::Compound(f, a) if f.as_ref() == "text" && a.len() == 1 => {
            Ok(("text/plain; charset=utf-8", atom(m, &a[0])?))
        }
        Term::Str(s) => Ok(("text/plain; charset=utf-8", s.to_string())),
        Term::Compound(f, a) if f.as_ref() == "json_value" && a.len() == 1 => {
            Ok(("application/json", json::encode(m, &a[0])?))
        }
        _ => Ok(("application/json", json::encode(m, t)?)),
    }
}

// Opt in by naming the secret LAM_HTTP_<name>. Never bind it to a Prolog variable.
fn credential(m: &Machine, key: &Term) -> Result<String> {
    let name = atom(m, key)?;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(domain_error("http_credential", key));
    }
    std::env::var(format!("LAM_HTTP_{name}"))
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| MachineError::UnificationFailed(String::new()))
}

fn client(m: &mut Machine, args: &[Term]) -> Result<()> {
    let url = atom(m, &args[0])?;
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(domain_error("http_url", &args[0]));
    }
    let mut timeout = lam_net::TIMEOUT;
    let mut status = None;
    let mut mime = None;
    let mut mode = "auto".to_string();
    let mut headers = Vec::new();
    for opt in m.prolog_list(args.last().unwrap())? {
        let (key, value) = option(m, &opt)?;
        match key.as_str() {
            "status_code" => status = Some(value),
            "media_type" => mime = Some(value),
            "timeout" => timeout = Duration::from_secs(number(m, &value)? as u64),
            "as" => {
                mode = atom(m, &value)?;
                if !matches!(mode.as_str(), "auto" | "atom" | "json" | "codes" | "stream") {
                    return Err(domain_error("http_option", &opt));
                }
            }
            "request_header" => match m.uf.resolve_ref(&value) {
                Term::Compound(eq, pair) if eq.as_ref() == "=" && pair.len() == 2 => {
                    let header = match m.uf.resolve_ref(&pair[1]) {
                        Term::Compound(f, args)
                            if f.as_ref() == "credential" && args.len() == 1 =>
                        {
                            credential(m, &args[0])?
                        }
                        Term::Compound(f, args) if f.as_ref() == "bearer" && args.len() == 1 => {
                            format!("Bearer {}", credential(m, &args[0])?)
                        }
                        _ => atom(m, &pair[1])?,
                    };
                    headers.push((atom(m, &pair[0])?, header))
                }
                _ => return Err(domain_error("http_option", &opt)),
            },
            _ => return Err(domain_error("http_option", &opt)),
        }
    }
    let post = if args.len() == 4 {
        Some(body(m, &args[1])?)
    } else {
        None
    };
    let post = post.as_ref().map(|(k, s)| (*k, s.as_bytes()));
    let ordinary = || lam_net::request_stream(&url, post, &headers, timeout);
    #[cfg(unix)]
    let reply = match &m.host.streams.borrow().turn {
        Some(turn) => {
            let signal = turn.interrupt.clone();
            let streaming = mode == "stream";
            lam_net::request_stream_interruptible(&url, post, &headers, timeout, move || {
                signal.poll(streaming)
            })
        }
        None => ordinary(),
    };
    #[cfg(not(unix))]
    let reply = ordinary();
    let reply = reply.map_err(net_error)?;
    if let Some(code) = status {
        m.unify(&code, &Term::Const(reply.status.into()))?;
    } else if !(200..300).contains(&reply.status) {
        return Err(error(Term::compound(
            "http_status",
            vec![Term::Const(reply.status.into())],
        )));
    }
    if let Some(target) = mime {
        m.unify(&target, &Term::str(media_type(&reply.content_type)))?;
    }
    if mode == "stream" {
        return crate::streams::sockets::attach_http(m, reply.body, &args[args.len() - 2]);
    }
    let reply = reply.buffer().map_err(net_error)?;
    let result = match mode.as_str() {
        "codes" => make_list(
            m,
            reply.body.into_iter().map(|b| Term::Const(b.into())),
            Term::str("[]"),
        )?,
        "json" => json::decode(m, &reply.body)?,
        "auto" if json_type(&reply.content_type) && !reply.body.is_empty() => {
            json::decode(m, &reply.body)?
        }
        _ => Term::str(String::from_utf8(reply.body).map_err(|_| {
            error(Term::compound(
                "representation_error",
                vec![Term::str("character")],
            ))
        })?),
    };
    m.unify(&args[args.len() - 2], &result)
}

fn dispatch(m: &mut Machine, r: IncomingRequest) -> Result<Reply> {
    let method = Term::str(r.method);
    let path = Term::str(r.path);
    let handler = Term::Var(m.next_var);
    let result = Term::Var(m.next_var + 1);
    m.next_var += 2;
    let route = Term::compound("route", vec![method.clone(), path.clone(), handler.clone()]);
    match cleanup::once(m, &route) {
        Err(e) if e.is_failure() => return Ok(Reply::text(404, "Not found")),
        other => other?,
    }
    let name = atom(m, &handler)?;
    let content = if json_type(&r.content_type) {
        match json::decode(m, &r.body) {
            Ok(t) => t,
            Err(_) => return Ok(Reply::text(400, "Invalid JSON")),
        }
    } else {
        match std::str::from_utf8(&r.body) {
            Ok(s) => Term::str(s),
            Err(_) => return Ok(Reply::text(400, "Expected UTF-8")),
        }
    };
    let request = Term::compound("request", vec![method, path, Term::str(r.query), content]);
    cleanup::once(m, &Term::compound(name, vec![request, result.clone()]))?;
    let (status, payload) = match m.uf.resolve_ref(&result) {
        Term::Compound(f, a) if f.as_ref() == "response" && a.len() == 2 => {
            let status = number(m, &a[0])?;
            if !(200..=599).contains(&status) {
                return Err(domain_error("http_status", &a[0]));
            }
            (status as u16, &a[1])
        }
        value => (200, value),
    };
    let (kind, text) = body(m, payload)?;
    Ok(Reply {
        status,
        content_type: kind.into(),
        body: text.into_bytes(),
    })
}

fn server(m: &mut Machine, options: &Term) -> Result<()> {
    let mut port_arg = Term::Const(8080);
    let mut limit = None;
    let mut announce = false;
    for opt in m.prolog_list(options)? {
        let (key, val) = option(m, &opt)?;
        match key.as_str() {
            "port" => port_arg = val,
            "max_requests" => limit = Some(number(m, &val)?),
            "announce" => {
                announce = match atom(m, &val)?.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err(domain_error("http_option", &opt)),
                }
            }
            _ => return Err(domain_error("http_option", &opt)),
        }
    }
    let dynamic = matches!(m.uf.resolve_ref(&port_arg), Term::Var(_));
    let listener =
        lam_net::listen(if dynamic { 0 } else { port(m, &port_arg)? }).map_err(net_error)?;
    let actual = listener.local_addr().map_err(net_error)?.port();
    if dynamic {
        m.unify(&port_arg, &Term::Const(actual.into()))?;
    }
    if announce {
        m.write_current_text(&format!("listening({actual}).\n"))?;
        m.flush_prolog_streams()?;
    }
    // Reuse the catalog and host, isolating every request's bindings, cuts,
    // trails and continuation. No request data is parsed as a Prolog goal.
    let exit = lam_net::serve(listener, limit, |req| {
        match m.with_isolated_search(|child, _, _| dispatch(child, req)) {
            Err(e @ MachineError::Halt(_)) => Err(e),
            Err(_) => Ok(Reply::text(500, "Handler failed")),
            Ok(reply) => Ok(reply),
        }
    })
    .map_err(net_error)?;
    exit.map_or(Ok(()), Err)
}

pub(crate) fn execute(m: &mut Machine, name: &str, args: &[Term]) -> Result<()> {
    match name {
        "http_credential" => credential(m, &args[0]).map(drop),
        "http_server" => server(m, &args[0]),
        "http_get" | "http_post" => client(m, args),
        _ => crate::streams::sockets::execute(m, name, args),
    }
}
