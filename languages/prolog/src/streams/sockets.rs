//! TCP connections use ordinary directional streams. Listeners and UDP
//! sockets instead own explicit handles because their operations are discrete.
use super::{stream_term, Device, Machine, Mode, Stream, Term};
use crate::{
    json::atom,
    library::{domain_error, error, instantiation, type_error},
    network::{net_error, port, Result},
};
use std::{
    io::BufReader,
    net::{TcpListener, TcpStream, UdpSocket},
};

#[derive(Debug)]
pub(super) enum Socket {
    Listener(TcpListener),
    Datagram(UdpSocket),
}

fn address(m: &Machine, t: &Term) -> Result<(String, u16)> {
    match m.uf.resolve_ref(t) {
        Term::Compound(name, args) if name.as_ref() == "address" && args.len() == 2 => {
            Ok((atom(m, &args[0])?, port(m, &args[1])?))
        }
        Term::Var(_) => Err(instantiation()),
        other => Err(type_error("socket_address", other)),
    }
}

fn handle(m: &Machine, t: &Term) -> Result<usize> {
    match m.uf.resolve_ref(t) {
        Term::Compound(f, a) if f.as_ref() == "$socket" && a.len() == 1 => {
            if let Term::Const(n) = m.uf.resolve_ref(&a[0]) {
                if m.host.streams.borrow().sockets.contains_key(&(*n as usize)) {
                    return Ok(*n as usize);
                }
            }
            Err(error(Term::compound(
                "existence_error",
                vec![Term::str("socket"), t.clone()],
            )))
        }
        Term::Var(_) => Err(instantiation()),
        other => Err(type_error("socket", other)),
    }
}

fn bind(m: &mut Machine, udp: bool, args: &[Term]) -> Result<()> {
    let dynamic = matches!(m.uf.resolve_ref(&args[0]), Term::Var(_));
    let p = if dynamic { 0 } else { port(m, &args[0])? };
    let (socket, addr) = if udp {
        let s = lam_net::datagram(p).map_err(net_error)?;
        let addr = s.local_addr().map_err(net_error)?;
        (Socket::Datagram(s), addr)
    } else {
        let s = lam_net::listen(p).map_err(net_error)?;
        let addr = s.local_addr().map_err(net_error)?;
        (Socket::Listener(s), addr)
    };
    if dynamic {
        m.unify(&args[0], &Term::Const(addr.port().into()))?;
    }
    let id = m.host.streams.borrow().next_id;
    m.unify(
        &args[1],
        &Term::compound("$socket", vec![Term::Const(id as i64)]),
    )?;
    let mut streams = m.host.streams.borrow_mut();
    streams.next_id += 1;
    streams.sockets.insert(id, socket);
    Ok(())
}

pub(crate) fn attach_http(
    m: &mut Machine,
    body: lam_net::ResponseBody,
    output: &Term,
) -> Result<()> {
    let id = m.host.streams.borrow().next_id;
    m.unify(output, &stream_term(id))?;
    let mut streams = m.host.streams.borrow_mut();
    streams.next_id += 1;
    streams.streams.insert(
        id,
        Stream::new(Device::Http(BufReader::new(body)), Mode::Read),
    );
    Ok(())
}

fn attach(m: &mut Machine, s: TcpStream, args: &[Term]) -> Result<()> {
    let (reader, writer) = lam_net::split(s).map_err(net_error)?;
    let id = m.host.streams.borrow().next_id;
    m.unify(&args[0], &stream_term(id))?;
    m.unify(&args[1], &stream_term(id + 1))?;
    let mut streams = m.host.streams.borrow_mut();
    streams.next_id += 2;
    streams.streams.insert(
        id,
        Stream::new(Device::Tcp(BufReader::new(reader)), Mode::Read),
    );
    streams.streams.insert(
        id + 1,
        Stream::new(Device::Tcp(BufReader::new(writer)), Mode::Write),
    );
    Ok(())
}

pub(crate) fn execute(m: &mut Machine, name: &str, args: &[Term]) -> Result<()> {
    match name {
        "tcp_listen" | "udp_open" => return bind(m, name == "udp_open", args),
        "tcp_connect" => {
            let (host, p) = if args.len() == 4 {
                (atom(m, &args[0])?, port(m, &args[1])?)
            } else {
                address(m, &args[0])?
            };
            let s = lam_net::connect(&host, p).map_err(net_error)?;
            return attach(m, s, &args[args.len() - 2..]);
        }
        _ => {}
    }
    let id = handle(m, &args[0])?;
    if name == "socket_close" {
        m.host.streams.borrow_mut().sockets.remove(&id);
        return Ok(());
    }
    let streams = m.host.streams.borrow();
    match (name, &streams.sockets[&id]) {
        ("tcp_accept", Socket::Listener(l)) => {
            let (s, _) = l.accept().map_err(net_error)?;
            drop(streams);
            attach(m, s, &args[1..])
        }
        ("udp_send", Socket::Datagram(s)) => {
            let (host, p) = address(m, &args[2])?;
            s.send_to(atom(m, &args[1])?.as_bytes(), (host.as_str(), p))
                .map_err(net_error)?;
            Ok(())
        }
        ("udp_receive", Socket::Datagram(s)) => {
            let mut buf = vec![0u8; 65536];
            let (len, addr) = s.recv_from(&mut buf).map_err(net_error)?;
            drop(streams);
            let text =
                std::str::from_utf8(&buf[..len]).map_err(|_| super::representation("character"))?;
            m.unify(&args[1], &Term::str(text))?;
            m.unify(
                &args[2],
                &Term::compound(
                    "address",
                    vec![
                        Term::str(addr.ip().to_string()),
                        Term::Const(addr.port().into()),
                    ],
                ),
            )
        }
        _ => Err(domain_error("socket_kind", &args[0])),
    }
}
