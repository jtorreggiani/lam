#![cfg(feature = "network")]
mod support;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use support::check;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn http_routes_json_errors_and_request_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.pl");
    let cli = env!("CARGO_BIN_EXE_lamc");
    std::fs::write(
        &path,
        r#"
        route(get,'/hello',hello).
        route(post,'/echo',echo).
        route(get,'/broken',broken).
        hello(request(get,'/hello',Q,''),json([message=Q])).
        echo(request(post,_,_,Body),response(201,Body)).
        broken(_,_) :- throw(internal_details).
        main :- http_server([port(0),announce(true),max_requests(7)]).
    "#,
    )
    .unwrap();
    let client = r#"
        main :- http_get('BASE/hello?name=ada',json([message='name=ada']),[]),
          http_post('BASE/echo',json([a=[1,2],b='✨']),json([a=[1,2],b='✨']),[status_code(201),as(json)]),
          http_post('BASE/echo','{oops}','Invalid JSON',[request_header('Content-Type'='application/json'),status_code(400)]),
          http_get('BASE/missing','Not found',[status_code(404)]),
          catch(http_get('BASE/missing',_,[]),error(http_status(404),_),write(missing)),
          http_get('BASE/broken','Handler failed',[status_code(500)]),
          http_get('BASE/hello?next',json([message=next]),[timeout(3)]),writeln(ok).
    "#;
    for compiled in [false, true] {
        let mut cmd = Command::new(cli);
        if compiled {
            assert!(Command::new(cli)
                .arg(&path)
                .output()
                .unwrap()
                .status
                .success());
            cmd.arg(path.with_extension("lam"));
        } else {
            cmd.arg(&path).arg("--execute");
        }
        let mut server = Server(cmd.stdout(Stdio::piped()).spawn().unwrap());
        let pipe = server.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(port) = line
                    .strip_prefix("listening(")
                    .and_then(|s| s.strip_suffix(")."))
                {
                    let _ = tx.send(port.parse::<u16>().unwrap());
                }
            }
        });
        let port = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("server startup");
        let file = dir.path().join("client.pl");
        std::fs::write(
            &file,
            client.replace("BASE", &format!("http://127.0.0.1:{port}")),
        )
        .unwrap();
        let mut cmd = Command::new(cli);
        if compiled {
            assert!(Command::new(cli)
                .arg(&file)
                .output()
                .unwrap()
                .status
                .success());
            cmd.arg(file.with_extension("lam"));
        } else {
            cmd.arg(file).arg("--execute");
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.ends_with(b"missingok\n"), "{output:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "server did not stop");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(server.0.wait().unwrap().success());
    }
}

#[test]
fn tcp_streams_roundtrip_and_close_writes() {
    check("main :- tcp_listen(P,L),tcp_connect('127.0.0.1',P,I,O),tcp_accept(L,R,W),socket_close(L),format(O,'~w~n',[hello]),close(O),read_line_to_string(R,hello),read_line_to_string(R,end_of_file),writeln(W,'world'),close(W),read_line_to_string(I,X),writeln(X),close(I),close(R).","world\n",true);
}
#[test]
fn udp_datagram_boundaries_and_cleanup() {
    check("main :- udp_open(P,S),udp_open(Q,T),udp_send(S,'λ',address('127.0.0.1',Q)),udp_receive(T,X,address('127.0.0.1',P)),writeln(X),socket_close(S),socket_close(T),catch(socket_close(S),error(existence_error(socket,_),_),writeln(closed)).","λ\nclosed\n",true);
}

#[test]
fn invalid_options_and_schemes_fail_before_io() {
    check("main :- catch(http_get('file:///tmp/x',_,[]),error(domain_error(http_url,_),_),write(url)),catch(http_get('http://127.0.0.1/',_,[as(bogus)]),error(domain_error(http_option,_),_),writeln(option)).","urloption\n",true);
}
