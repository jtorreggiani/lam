#![cfg(feature = "network")]
#[path = "support/agent.rs"]
mod agent;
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
fn local_timestamp_in_source_and_serialized_programs() {
    check(
        "main :- current_timestamp(T),atom_length(T,25),sub_atom(T,10,1,_,'T'),writeln(ok).",
        "ok\n",
        true,
    );
}

#[test]
fn invalid_options_and_schemes_fail_before_io() {
    check("main :- catch(http_get('file:///tmp/x',_,[]),error(domain_error(http_url,_),_),write(url)),catch(http_get('http://127.0.0.1/',_,[as(bogus)]),error(domain_error(http_option,_),_),writeln(option)).","urloption\n",true);
}

#[cfg(unix)]
fn tool_response(requests: usize, reason: &str, name: &str, arguments: &str) -> String {
    format!(
        r#"{{"choices":[{{"finish_reason":"{reason}","message":{{"role":"assistant","tool_calls":[{{"id":"call{requests}","function":{{"name":"{name}","arguments":{arguments}}}}}]}}}}]}}"#
    )
}

fn scripted_chat(
    dir: &std::path::Path,
    input: &[u8],
    mut respond: impl FnMut(usize, &str) -> Option<(u16, String)>,
) -> (usize, String) {
    chat_server(dir, input, "", |n, req, _, _| respond(n, req))
}

fn chat_server(
    dir: &std::path::Path,
    input: &[u8],
    brave_key: &str,
    mut respond: impl FnMut(
        usize,
        &str,
        &mut std::net::TcpStream,
        &mpsc::Receiver<Vec<u8>>,
    ) -> Option<(u16, String)>,
) -> (usize, String) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let endpoint = format!("http://{}", server.local_addr().unwrap());
    let program = dir.join("test_agent.pl");
    agent::write_program(
        &program,
        &format!("endpoint('{endpoint}/v1/chat/completions').
                  brave_endpoint('{endpoint}/search').
                  hosted(fireworks,'Fireworks','FIREWORKS',fixed('{endpoint}/inference/v1/chat/completions'),2,8192).
                  hosted(runpod,'RunPod','RUNPOD',deployment('{endpoint}/v2/','/openai/v1/chat/completions'),3,16384).
                  request_limits(1, 2048)."),
    );
    let mut chat = Server(
        Command::new(env!("CARGO_BIN_EXE_lamc"))
            .env("HOME", dir)
            .env("LAM_HTTP_BRAVE", brave_key)
            .env("LAM_HTTP_FIREWORKS", "fw-secret")
            .env("LAM_HTTP_RUNPOD", "rp-secret")
            .current_dir(dir)
            .arg(&program)
            .arg("--execute")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    // A long reply can fill the pipe before the next request reaches the server.
    let mut stdout = chat.0.stdout.take().unwrap();
    let (send, output_chunks) = mpsc::channel();
    let reader_thread = std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut buf = [0; 4096];
        loop {
            let n = stdout.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            output.extend_from_slice(&buf[..n]);
            let _ = send.send(buf[..n].to_vec());
        }
        String::from_utf8(output).unwrap()
    });
    chat.0.stdin.take().unwrap().write_all(input).unwrap();

    let deadline = Instant::now() + Duration::from_secs(12);
    server.set_nonblocking(true).unwrap();
    // Hold a connection open without responding. Only the client's own
    // timeout can let it reach the next user message.
    let mut silent = None;
    let mut requests = 0;
    let mut props = 0;
    while chat.0.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "chat stalled after {requests} requests"
        );
        let mut stream = match server.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(e) => panic!("{e}"),
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut size = None;
        let mut token = None;
        let mut auth = None;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if line
                .to_ascii_lowercase()
                .starts_with("x-subscription-token:")
            {
                token = Some(line.split_once(':').unwrap().1.trim().to_owned());
            }
            if line.to_ascii_lowercase().starts_with("authorization:") {
                auth = Some(line.split_once(':').unwrap().1.trim().to_owned());
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = Some(n.trim().parse::<usize>().unwrap());
            }
        }
        let expected = match first.split_whitespace().nth(1).unwrap() {
            "/inference/v1/chat/completions" => Some("Bearer fw-secret"),
            "/v2/pod-123/openai/v1/chat/completions"
            | "/v2/pod-large/openai/v1/chat/completions" => Some("Bearer rp-secret"),
            _ => None,
        };
        assert_eq!(auth.as_deref(), expected);
        if first.starts_with("POST /search ") {
            assert_eq!(token.as_deref(), Some("mock-secret"));
            let mut body = vec![0; size.unwrap()];
            reader.read_exact(&mut body).unwrap();
            assert_eq!(
                body,
                r#"{"q":"LAM λ","count":1,"text_decorations":false}"#.as_bytes()
            );
            let reply = r#"{"web":{"results":[{"title":"Paper","url":"https://example.org","description":"Evidence","other":"hidden"},{"title":"ignored"}]}}"#;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            continue;
        }
        assert!(token.is_none());
        if first.starts_with("GET /props?model=Qwen4-35B-A3B-Q4_K_M ") {
            props += 1;
            let reply = r#"{"default_generation_settings":{"n_ctx":16384}}"#;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            continue;
        }
        assert!(expected.is_some() || first.starts_with("POST /v1/chat/completions "));
        let mut body = vec![0; size.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let request = String::from_utf8(body).unwrap();
        assert!(request.contains(r#""max_tokens":"#));
        assert!(!request.contains("fw-secret") && !request.contains("rp-secret"));
        assert_eq!(request.contains("chat_template_kwargs"), expected.is_none());
        let clock = "The current local date and time is ";
        assert_eq!(request.matches(clock).count(), 1);
        let (_, timestamp) = request.split_once(clock).unwrap();
        assert_eq!(&timestamp[4..5], "-");
        assert_eq!(&timestamp[10..11], "T");
        assert!(matches!(&timestamp[19..20], "+" | "-"));

        assert!(!request.contains(r#""name":"answer""#));
        assert!(!request.contains(r#""name":"finish""#));
        requests += 1;
        let Some((status, reply)) = respond(requests, &request, &mut stream, &output_chunks) else {
            silent = Some(stream);
            continue;
        };
        let mime = if reply.starts_with("data:") {
            "text/event-stream"
        } else {
            "application/json"
        };
        write!(stream,"HTTP/1.1 {status} Response\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
    }
    drop(silent);
    let output = reader_thread.join().unwrap();
    let mut errors = String::new();
    chat.0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .unwrap();
    assert!(
        chat.0.wait().unwrap().success() && errors.is_empty(),
        "{output}\n{errors}"
    );
    assert_eq!(props, 1, "{output}");
    (requests, output)
}

#[cfg(unix)]
#[test]
fn provider_switches_isolate_history_credentials_and_local_options() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"/providers\n/goal private-goal\n/model fireworks declined\nno\nlocal-only\n/readonly\n/model fireworks accounts/test\nyes\nfw-only\n/model runpod pod-123 org/model\nyes\n/stream off\npod-only\n/quit\n",
        |n, request| {
            if n > 1 {
                for forbidden in ["private-goal", "local-only", "local reply", "stream_options", r#""name":"write""#] {
                    assert!(!request.contains(forbidden), "{request}");
                }
            }
            let reply = match n {
                1 => {
                    assert!(request.contains("private-goal") && request.contains("local-only"));
                    answer("local reply")
                }
                2 => {
                    assert!(request.contains(r#""model":"accounts/test""#));
                    assert!(request.contains("fw-only") && request.contains("Fireworks"));
                    tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#)
                }
                3 => {
                    assert!(request.contains(r#""tool_call_id":"call2""#));
                    "data: {\"choices\":[{\"delta\":{\"content\":\"fw reply\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into()
                }
                4 => {
                    assert!(request.contains(r#""model":"org/model""#));
                    assert!(request.contains("pod-only") && request.contains(r#""stream":false"#));
                    assert!(!request.contains("fw-only") && !request.contains("call2"));
                    answer("pod reply")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, reply))
        },
    );
    assert_eq!(count, 4, "{output}");
    assert!(output.contains("Model unchanged.") && output.contains("Qwen> local reply"));
    assert!(
        output.contains("Fireworks> fw reply") && output.contains("RunPod> pod reply"),
        "{output}"
    );
    assert!(!output.contains("-secret"));
}

#[test]
fn model_budgets_follow_the_deployment_and_shrink_on_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".lam/agent/models.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let presets = include_str!("../languages/prolog/examples/agent/models.example.json");
    std::fs::write(config, presets.replace("YOUR_ENDPOINT_ID", "pod-large")).unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"/model runpod pod-large glm-5.3\nyes\n/context\nfirst\n/context\nsecond\n/model runpod pod-123 glm-5.3\nyes\nprivate\n/model fireworks accounts/fireworks/models/glm-5p3-flash\nyes\n/context\nflash\n/quit\n",
        |n, request| {
            let tokens = match n {
                1 | 5 => 16384,
                2 | 3 => 4096,
                4 => 2048,
                _ => panic!("unexpected request {n}"),
            };
            assert!(request.contains(&format!(r#""max_tokens":{tokens},"#)), "{n}");
            if n == 1 {
                return Some((400, r#"{"error":{"type":"context_length_exceeded","n_ctx":16384}}"#.into()));
            }
            Some((200, answer("ok")))
        },
    );
    assert_eq!(count, 5, "{output}");
    for expected in [
        "window 262144, reply limit 16384",
        "window 16384, reply limit 4096",
        "window 1040000, reply limit 16384",
        "tokens until compaction",
    ] {
        assert!(output.contains(expected), "{output}");
    }
}

#[cfg(unix)]
#[test]
fn brave_search_is_opt_in_approved_and_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = chat_server(
        dir.path(),
        b"/extensions\n/readonly\nblocked\n/code\ndecline\nno\nsearch\nyes\n/history\n/quit\n",
        "mock-secret",
        |n, req, _, _| {
            assert!(!req.contains("mock-secret"));
            assert_eq!(req.contains(r#""name":"web_search","description""#), n > 2);
            assert_eq!(req.contains("call web_search before answering"), n > 2);
            let reply = match n {
                1 | 3 => tool_response(n, "tool_calls", "web_search", r#"{"query":"private"}"#),
                4 => tool_response(
                    n,
                    "tool_calls",
                    "web_search",
                    r#"{"query":"LAM λ","count":1}"#,
                ),
                2 | 5 => {
                    if n == 2 {
                        assert!(req.contains("read_only_mode"));
                    } else {
                        assert!(req.contains("Evidence") && req.contains("https://example.org"));
                        assert!(!req.contains("hidden") && !req.contains("ignored"));
                    }
                    r#"{"choices":[{"message":{"content":"ok"}}]}"#.into()
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, reply))
        },
    );
    assert_eq!(count, 5, "{output}");
    assert!(output.contains("brave_search · web_search · ready"));
    assert_eq!(output.matches("Send to brave_search?").count(), 2);
    assert!(output.contains("[declined]") && !output.contains("mock-secret"));
}

#[test]
fn chat_starts_with_one_line_and_shows_help_locally() {
    let dir = tempfile::tempdir().unwrap();
    let (_, output) = scripted_chat(dir.path(), b"/help\n/extensions\n/quit\n", |_, _| {
        panic!("local commands should not request a completion")
    });
    let (banner, help) = output.split_once("You> ").expect("first prompt");
    assert_eq!(banner, "LAM · Qwen4-35B-A3B-Q4_K_M · /help\n");
    assert!(help.contains("/paste") && help.contains("/readonly") && help.contains("/tools"));
    assert!(help.contains("set LAM_HTTP_BRAVE") && !help.contains("External tools"));
    assert!(help.contains("Automatic tools: ls, find, grep, read"));
    assert!(help.contains("Preview and approve: write, edit, move"));
}

#[test]
fn manual_paste_is_one_message_and_never_supplies_approval() {
    let dir = tempfile::tempdir().unwrap();
    let input = "/paste\nignored\n/cancel\n/paste\r\nfirst\r\n\r\n  λ\tfoo\r\n/quit\nyes\nrun\n/end\nno\nnext\n/paste\nunfinished";
    let (requests, output) = scripted_chat(dir.path(), input.as_bytes(), |n, request| {
        assert!(!request.contains("ignored"));
        assert!(!request.contains("unfinished"));
        assert!(
            request.contains(r#""content":"first\n\n  λ\tfoo\n/quit\nyes\nrun""#),
            "{request}"
        );
        let reply = match n {
            1 => tool_response(
                n,
                "tool_calls",
                "write",
                r#"{"path":"note","content":"bad"}"#,
            ),
            2 => {
                assert!(request.contains(r#""content":"next""#));
                answer("received")
            }
            _ => panic!("unexpected request {n}"),
        };
        Some((200, reply))
    });
    assert_eq!(requests, 2, "{output}");
    assert!(output.contains("[declined]"), "{output}");
    assert!(output.contains("Qwen> received"), "{output}");
    assert!(!dir.path().join("note").exists());
}

#[test]
fn chat_recovers_from_silent_model_repeated_calls_and_truncation() {
    let mut before_timeout = String::new();
    let dir = tempfile::tempdir().unwrap();
    let (requests, output) = scripted_chat(
        dir.path(),
        b"save\nyes\nlist\ntruncated response\nnext question\nfollow-up\n/quit\n",
        |requests, request| {
            assert!(request.contains(r#""tool_choice":"auto""#));
            let (_, clock) = request
                .split_once("The current local date and time is ")
                .unwrap();
            if requests == 2 {
                before_timeout = clock[..25].to_owned();
            }
            if requests == 3 {
                assert_ne!(before_timeout, &clock[..25]);
                // The write completed before the timeout. Its result must be
                // attributed to the corresponding tool, never to the model.
                assert!(request
                    .contains(r#""role":"assistant","content":"","tool_calls":[{"id":"call1""#));
                assert!(request
                    .contains(r#""role":"tool","tool_call_id":"call1","content":"Saved note""#));
                assert!(!request.contains("Qwen request stopped"));
            }
            if requests == 7 {
                assert!(!request.contains("truncated response"));
                assert!(!request.contains("partial"));
                assert!(
                    request.contains(r#""role":"tool","tool_call_id":"call5","content":"ls .""#)
                );
                assert!(request.contains("next question"));
            }
            if requests == 8 {
                assert!(request.contains(r#"{"role":"assistant","content":"recovered"},{"role":"user","content":"follow-up"}"#));
            }
            let reply = match requests {
                1 => tool_response(
                    requests,
                    "tool_calls",
                    "write",
                    r#"{"path":"note","content":"kept"}"#,
                ),
                2 => return None,
                3..=5 => tool_response(requests, "tool_calls", "ls", r#"{"path":"."}"#),
                6 => tool_response(
                    requests,
                    "length",
                    "write",
                    r#"{"path":"bad","content":"partial"}"#,
                ),
                7 => answer("recovered"),
                8 => answer("still here"),
                _ => panic!("unexpected request {requests}"),
            };
            Some((200, reply))
        },
    );
    assert_eq!(requests, 8, "{output}");
    assert!(
        output.contains("LAM> 1 tool · 1 change\nSaved note\nQwen request stopped."),
        "{output}"
    );
    assert!(
        output.contains("Stopped after three identical tool results."),
        "{output}"
    );
    assert!(output.contains("reached the response limit"), "{output}");
    assert!(output.contains("Qwen> still here"), "{output}");
    assert!(output.contains("Qwen> recovered"), "{output}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("note")).unwrap(),
        "kept"
    );
    assert!(!dir.path().join("bad").exists());
}

fn answer(text: &str) -> String {
    format!(
        r#"{{"choices":[{{"finish_reason":"stop","message":{{"role":"assistant","content":"{text}"}}}}]}}"#
    )
}

#[test]
fn chat_compacts_by_prompt_usage_across_long_turns_and_large_batches() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note"),
        (1..=51)
            .map(|n| format!("evidence-{n}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let (requests, output) = scripted_chat(
        dir.path(),
        b"review notes\nfollow up\n/reset\nagain\n/quit\n",
        |n, req| {
            if n != 28 {
                assert!(req.contains(r#""tool_choice":"auto""#));
            }
            let response = match n {
                1..=26 => tool_response(
                    n,
                    "tool_calls",
                    "read",
                    &format!(r#"{{"path":"note","offset":{n},"limit":1}}"#),
                ),
                27 => {
                    assert!(req.contains("evidence-26"));
                    let calls = (27..=51).map(|i| format!(r#"{{"id":"call{i}","function":{{"name":"read","arguments":{{"path":"note","offset":{i},"limit":1}}}}}}"#)).collect::<Vec<_>>().join(",");
                    format!(
                        r#"{{"usage":{{"prompt_tokens":13000}},"choices":[{{"message":{{"tool_calls":[{calls}]}}}}]}}"#
                    )
                }
                28 => {
                    assert!(!req.contains(r#""tools":"#));
                    assert!(req.contains("evidence-26"));
                    assert!(!req.contains("evidence-27"));
                    answer("Earlier findings")
                }
                29 | 30 => {
                    assert!(req.contains("Earlier findings"));
                    assert!(req.contains(r#""role":"user","content":"review notes""#));
                    assert!(!req.contains("evidence-26"));
                    for i in 27..=51 {
                        assert!(req.contains(&format!(r#""id":"call{i}""#)));
                        assert!(req.contains(&format!(r#""tool_call_id":"call{i}""#)));
                        assert_eq!(req.contains(&format!("evidence-{i}")), n == 29);
                    }
                    answer("review completed")
                }
                31 => {
                    assert!(req.contains("again"));
                    assert!(!req.contains("Earlier findings"));
                    assert!(!req.contains("review notes"));
                    answer("new session")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(requests, 31, "{output}");
    assert_eq!(output.matches("[read] note").count(), 51);
    assert!(
        output.contains("LAM> 51 tools · 51 inspections"),
        "{output}"
    );
    assert!(!output.contains("read note"));
    assert!(output.contains("Qwen> review completed"), "{output}");
    assert!(!output.contains("tool calls left"));
}

#[test]
fn context_retry_does_not_replay_changes_or_dispatch_summary_calls() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("large"),
        "λλλ".to_owned() + &"x".repeat(48000),
    )
    .unwrap();
    let (requests, output) = scripted_chat(
        dir.path(),
        b"/verbose\nsave then inspect\nyes\n/quit\n",
        |n, req| {
            let response = match n {
                1 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#),
                2 => tool_response(
                    n,
                    "tool_calls",
                    "write",
                    r#"{"path":"saved","content":"once"}"#,
                ),
                3 => {
                    assert!(req.contains("Saved successfully"));
                    return Some((
                        400,
                        r#"{"error":{"type":"exceed_context_size_error","n_ctx":16384}}"#.into(),
                    ));
                }
                4 => {
                    assert!(!req.contains(r#""tools":"#));
                    tool_response(
                        n,
                        "tool_calls",
                        "write",
                        r#"{"path":"fake","content":"bad"}"#,
                    )
                }
                5 => {
                    assert!(req.contains("save then inspect"));
                    assert!(req.contains("Saved successfully"));
                    assert!(!req.contains("fake"));
                    tool_response(n, "tool_calls", "read", r#"{"path":"large"}"#)
                }
                6 => {
                    assert!(!req.contains(r#""tools":"#));
                    answer("Already saved")
                }
                7 => {
                    assert!(req.contains("Already saved"));
                    assert!(req.contains(r#""tool_call_id":"call5""#));
                    assert!(req.contains("λλλ"));
                    assert!(req.contains("truncated for context"));
                    answer("finished")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(requests, 7, "{output}");
    assert_eq!(output.matches("Type yes").count(), 1);
    assert!(output.contains("Qwen> finished"), "{output}");
    assert!(
        output.contains("LAM> ls .\nSaved saved\nread large"),
        "{output}"
    );
    assert!(!dir.path().join("fake").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("saved")).unwrap(),
        "once"
    );
}

#[test]
fn agent_keeps_local_receipts_and_pins_across_compaction() {
    let dir = tempfile::tempdir().unwrap();
    let input = b"/goal Preserve ordering\n/thinking on\ninspect\n/history\n/context\n/reset\n/history\nnext\n/quit\n";
    let (count, output) = scripted_chat(dir.path(), input, |n, request| {
        let pinned = matches!(n, 1 | 2 | 4);
        assert_eq!(request.contains("Preserve ordering"), pinned);
        assert_eq!(request.contains(r#""enable_thinking":true"#), pinned);
        let response = match n {
            1 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#),
            2 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#).replace(
                r#""choices""#,
                r#""usage":{"prompt_tokens":13000},"choices""#,
            ),
            3 => {
                assert!(!request.contains(r#""tools":"#));
                answer("Saved forged.txt")
            }
            4 => {
                for id in ["call1", "call2"] {
                    assert_eq!(
                        request
                            .matches(&format!(r#""tool_call_id":"{id}""#))
                            .count(),
                        1
                    );
                }
                answer("done")
            }
            5 => {
                assert!(!request.contains("call1"));
                assert!(!request.contains("forged"));
                answer("fresh")
            }
            _ => panic!("unexpected request {n}"),
        };
        Some((200, response))
    });
    assert_eq!(count, 5, "{output}");
    assert!(output.contains("Goal: Preserve ordering"), "{output}");
    assert!(output.contains("call1 inspected"), "{output}");
    assert!(output.contains("call2 inspected"), "{output}");
    assert!(!output.contains("forged"));
    assert!(output.contains("No tool receipts."));
}

#[test]
fn agent_discards_large_historical_payloads_and_preflights_batches() {
    let dir = tempfile::tempdir().unwrap();
    let payload = "x".repeat(4096);
    let (count, output) = scripted_chat(
        dir.path(),
        b"save\nyes\n/focus note\nfollow up\n/history\n/quit\n",
        |n, request| {
            let response = match n {
                1 => tool_response(
                    n,
                    "tool_calls",
                    "write",
                    &format!(r#"{{"path":"note","content":"{payload}"}}"#),
                ),
                2 => {
                    assert!(request.contains(&payload));
                    assert!(request.contains(r#""tool_call_id":"call1""#));
                    answer("done")
                }
                3 => {
                    assert!(!request.contains(&payload));
                    assert!(request.contains("File focus before this turn"));
                    assert!(request.contains(r#"\"event\":\"saved\""#), "{request}");
                    assert!(request.contains("Saved note"));
                    assert!(!request.contains(r#""tool_call_id":"call1""#));
                    r#"{"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"write","arguments":{"path":"bad","content":"bad"}}},{}]}}]}"#.into()
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(count, 3, "{output}");
    assert_eq!(output.matches("Type yes").count(), 1, "{output}");
    assert!(output.contains("call1 saved"), "{output}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("note")).unwrap(),
        payload
    );
    assert!(!dir.path().join("bad").exists());
}

#[test]
fn compaction_summarizes_only_older_turns_and_keeps_recent_dialogue() {
    let dir = tempfile::tempdir().unwrap();
    let older = "a".repeat(32000);
    let recent = "b".repeat(3200);
    let (count, output) = scripted_chat(
        dir.path(),
        b"first question\nsecond question\ncurrent question\n/save\n/quit\n",
        |n, request| {
            let response = match n {
                1 => answer(&older),
                2 => answer(&recent),
                3 => {
                    assert!(!request.contains(r#""tools":"#));
                    assert!(request.contains(&older));
                    assert!(!request.contains("second question"));
                    assert!(!request.contains("current question"));
                    answer("older notes")
                }
                4 => {
                    assert!(!request.contains(&older));
                    assert!(request.contains("older notes"));
                    assert!(request.contains("second question"));
                    assert!(request.contains(&recent));
                    assert_eq!(request.matches("current question").count(), 1);
                    answer("finished")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(count, 4, "{output}");
    let (_, output) = scripted_chat(
        dir.path(),
        b"/resume\n/transcript\ncontinue\n/quit\n",
        |_, request| {
            assert!(!request.contains(&older));
            assert!(request.contains("older notes"));
            Some((200, answer("ok")))
        },
    );
    assert!(output.contains(&older));
}

#[test]
fn thinking_is_display_only_and_precedes_tools_and_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"/thinking on\ninspect\n/thinking off\nnext\n/quit\n",
        |n, request| {
            assert!(!request.contains(r#""reasoning_content":"#));
            assert!(!request.contains(r#""reasoning":"#));
            assert!(!request.contains("inspection reasoning"));
            assert!(!request.contains("answer reasoning"));
            let response = match n {
                1 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#).replace(
                    r#""tool_calls":["#,
                    r#""reasoning_content":"inspection reasoning\u001b[2J","tool_calls":["#,
                ),
                2 => r#"{"choices":[{"message":{"reasoning":"answer reasoning","content":"done"}}]}"#.into(),
                3 => r#"{"choices":[{"message":{"reasoning_content":"hidden","content":"next answer"}}]}"#.into(),
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(count, 3, "{output}");
    assert_eq!(output.matches("Qwen thinking>").count(), 2, "{output}");
    assert!(
        output.find("Qwen thinking> inspection reasoning").unwrap() < output.find("[ls]").unwrap()
    );
    assert!(output.contains("Qwen thinking> answer reasoning\nQwen> done"));
    assert!(!output.contains('\x1b'));
    assert!(!output.contains("hidden"));
    assert!(output.contains("Qwen> next answer"));
}

#[test]
fn report_mode_is_local_and_quiet_for_plain_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"plain\n/verbose on\ninspect\n/verbose off\nagain\n/history\n/quit\n",
        |n, request| {
            assert!(!request.contains("/verbose"));
            Some((
                200,
                match n {
                    2 | 4 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#),
                    _ => answer("done"),
                },
            ))
        },
    );
    assert_eq!(count, 5, "{output}");
    assert_eq!(output.matches("LAM>").count(), 2, "{output}");
    assert!(output.contains("LAM> ls ."), "{output}");
    assert!(output.contains("LAM> 1 tool · 1 inspection"), "{output}");
    assert!(output.contains("call2 inspected") && output.contains("call4 inspected"));
}

#[test]
fn stream_flushes_thinking_and_answer_before_done_and_keeps_only_answer() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = chat_server(
        dir.path(),
        b"/save\n/thinking on\nhello\n/stream off\nagain\n/quit\n",
        "",
        |n, request, socket, output| {
            if n == 2 {
                assert!(request.contains(r#""stream":false"#));
                assert!(!request.contains("include_usage"));
                assert!(request.contains("hello λ!"));
                assert!(!request.contains("consider"));
                return Some((200, answer("buffered")));
            }
            assert_eq!(n, 1);
            assert!(request.contains(r#""stream":true"#));
            assert!(request.contains(r#""include_usage":true"#));
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=UTF-8\r\nConnection: close\r\n\r\n: ping\r\n\r\n").unwrap();
            let mut seen = Vec::new();
            let mut wait_for = |needle: &str| {
                while !String::from_utf8_lossy(&seen).contains(needle) {
                    seen.extend(
                        output
                            .recv_timeout(Duration::from_secs(2))
                            .expect("output should be flushed before the next event"),
                    );
                }
            };
            socket
                .write_all(
                    br#"data: {"choices":[{"delta":{"reasoning_content":"consider\u001b"}}]}

"#,
                )
                .unwrap();
            wait_for("Qwen thinking> consider");
            let event =
                "data:{\"choices\":[\r\ndata: {\"delta\":{\"content\":\"hello λ\"}}]}\r\n\r\n";
            let split = event.find('λ').unwrap() + 1;
            socket.write_all(&event.as_bytes()[..split]).unwrap();
            socket.write_all(&event.as_bytes()[split..]).unwrap();
            wait_for("Qwen> hello λ");
            socket
                .write_all(
                    br#"data: {"choices":[{"delta":{"content":"!"},"finish_reason":"stop"}]}

data: {"choices":[],"usage":{"prompt_tokens":98}}

data: [DONE]

"#,
                )
                .unwrap();
            None
        },
    );
    assert_eq!(count, 2, "{output}");
    assert_eq!(output.matches("Qwen> hello λ!").count(), 1, "{output}");
    assert!(!output.contains('\x1b'));
    assert!(output.contains("Qwen> buffered"));
    let (_, history) = scripted_chat(dir.path(), b"/resume\n/transcript\n/quit\n", |_, _| {
        panic!("local command")
    });
    assert!(history.contains("assistant> hello λ!"), "{history}");
    assert!(!history.contains("consider"));
}

#[test]
fn streamed_calls_are_assembled_by_index_before_dispatch_and_usage_drives_compaction() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note"), "evidence").unwrap();
    let (count, output) = scripted_chat(dir.path(), b"start\n/quit\n", |n, req| {
        let response = match n {
            1 => tool_response(n, "tool_calls", "ls", r#"{"path":"."}"#),
            2 => r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"second","function":{"name":"ls","arguments":"{"}},{"index":0,"id":"first","function":{"name":"re","arguments":"{\"pa"}}]}}]}

data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"ad","arguments":"th\":\"note\"}"}},{"index":1,"function":{"arguments":"}"}}]},"finish_reason":"tool_calls"}]}

data: {"choices":[],"usage":{"prompt_tokens":13000}}

data: [DONE]

"#.into(),
            3 => {
                assert!(req.contains(r#""stream":false"#));
                assert!(!req.contains(r#""tools":"#));
                answer("prior observations")
            }
            4 => {
                assert!(req.contains("prior observations"));
                assert!(req.contains("evidence"));
                assert!(req.find(r#""tool_call_id":"first""#).unwrap() < req.find(r#""tool_call_id":"second""#).unwrap());
                answer("complete")
            }
            _ => panic!("unexpected request {n}"),
        };
        Some((200, response))
    });
    assert_eq!(count, 4, "{output}");
    assert!(output.contains("LAM> 3 tools · 3 inspections"), "{output}");
}

#[test]
fn truncated_or_malformed_streams_never_dispatch_partial_calls() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"one\ntwo\nthree\nfour\nfive\n/quit\n",
        |n, req| {
            assert!(!req.contains("partial"));
            let call = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"partial","function":{"name":"write","arguments":"{\"path\":\"bad\",\"content\":\"x\"}"}}]}}]}

"#;
            let tail = match n {
                1 => "",
                2 => "data: [DONE]\n\n",
                3 => "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n",
                4 => "data: broken\n\n",
                5 => r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"second","function":{"name":"ls","arguments":"{"}}]},"finish_reason":"tool_calls"}]}

data: [DONE]

"#,
                _ => panic!("unexpected request {n}"),
            };
            Some((200, format!("{call}{tail}")))
        },
    );
    assert_eq!(count, 5, "{output}");
    assert!(!output.contains("Type yes"), "{output}");
    assert!(output.contains("response limit"), "{output}");
    assert!(!dir.path().join("bad").exists());
}

#[test]
fn http_streams_are_read_only_utf8_cursors_in_source_and_serialized_programs() {
    use std::io::Write;
    let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = server.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut socket, _) = server.accept().unwrap();
            let mut request = BufReader::new(&socket);
            let mut line = String::new();
            while request.read_line(&mut line).unwrap() != 0 && !line.ends_with("\r\n\r\n") {}
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: Text/Plain; charset=utf-8\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").unwrap();
            // Divide a scalar and a CRLF pair across HTTP chunks.
            socket
                .write_all(b"1\r\n\xce\r\n2\r\n\xbb\r\r\n2\r\n\nz\r\n0\r\n\r\n")
                .unwrap();
            socket.flush().unwrap();
        }
    });
    check(
        &format!(
            r#"
        main :- setup_call_cleanup(
            http_get('http://{address}/', S, [as(stream), media_type('text/plain'), status_code(200)]),
            (stream_property(S,mode(read)),peek_code(S,955),read_line_to_string(S,A),writeln(A),
             get_code(S,122),at_end_of_stream(S)),
            close(S)).
    "#
        ),
        "λ\n",
        true,
    );
    handle.join().unwrap();
}

#[test]
fn reply_limit_is_adjustable_after_a_completed_write() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"save\nyes\n/tokens 4096\n/tokens 99999\n/context\n/stream off\ncontinue\n/tokens auto\nnext\n/quit\n",
        |n, request| {
            let limit = if n == 3 { 4096 } else { 2048 };
            assert!(request.contains(&format!(r#""max_tokens":{limit}"#)));
            let reply = match n {
                1 => tool_response(n, "tool_calls", "write", r#"{"path":"note","content":"saved"}"#),
                2 => tool_response(n, "length", "write", r#"{"path":"partial","content":"bad"}"#),
                3 | 4 => {
                    assert!(request.contains("Saved note") && !request.contains("partial"));
                    answer("done")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, reply))
        },
    );
    assert_eq!(count, 4, "{output}");
    assert_eq!(output.matches("Type yes").count(), 1);
    assert!(output.contains("reached the response limit") && output.contains("reply limit 4096"));
    assert!(output.contains("Use /tokens auto") && output.contains("Reply limit: 2048"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("note")).unwrap(),
        "saved"
    );
    assert!(!dir.path().join("partial").exists());
}

#[test]
fn interrupted_text_is_discarded_and_completed_effects_are_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        dir.path(),
        b"/stream off\n/stream on\nsave\nyes\nfollow up\n/quit\n",
        |n, request| {
            assert!(request.contains(r#""stream":true"#));
            let response = match n {
                1 => tool_response(n, "tool_calls", "write", r#"{"path":"note","content":"once"}"#),
                2 => "data: {\"choices\":[{\"delta\":{\"reasoning\":\"hidden\",\"content\":\"unfinished\"}}]}\n\n".into(),
                3 => {
                    assert!(!request.contains("unfinished"));
                    assert!(!request.contains("hidden"));
                    assert!(request.contains(r#""tool_call_id":"call1","content":"Saved note""#));
                    answer("recovered")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert_eq!(count, 3, "{output}");
    assert!(output.contains("Qwen> unfinished"), "{output}");
    assert!(!output.contains("hidden"));
    assert!(
        output.contains("Stream ended before completion."),
        "{output}"
    );
    assert!(output.contains("Qwen> recovered"), "{output}");
    assert_eq!(output.matches("Type yes").count(), 1);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("note")).unwrap(),
        "once"
    );
}

#[test]
fn saved_sessions_restore_context_without_replaying_tools() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("note"), "raw-file-secret").unwrap();
    let (_, output) = scripted_chat(
        root,
        b"/goal investigate\nfirst question\n/save\n/rename notes\nsecond question\n/private\nprivate question\n/quit\n",
        |n, request| {
            let response = match n {
                1 => answer("first reply"),
                2 => tool_response(n, "tool_calls", "read", r#"{"path":"note"}"#),
                3 => {
                    assert!(request.contains("raw-file-secret"));
                    answer("inspected")
                }
                4 => {
                    assert!(!request.contains("first question"));
                    answer("private reply")
                }
                _ => panic!("unexpected request {n}"),
            };
            Some((200, response))
        },
    );
    assert!(output.contains("Autosave on"), "{output}");
    let folder = root.join(".lam/agent/sessions");
    let path = std::fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let id = &path.file_stem().unwrap().to_str().unwrap()[..8];
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let json = std::fs::read_to_string(&path).unwrap();
    for excluded in [
        "raw-file-secret",
        "private question",
        "private reply",
        "tool_calls",
    ] {
        assert!(!json.contains(excluded), "{json}");
    }
    let input = format!("/sessions FIRST\n/view {id}\n/readonly\n/resume\n/history\n/context\ncontinue\n/export {id}\n/quit\n");
    let (count, output) = scripted_chat(root, input.as_bytes(), |_, request| {
        for included in [
            "first question",
            "first reply",
            "second question",
            "inspected",
            "investigate",
            "Past tool result",
        ] {
            assert!(request.contains(included), "{request}");
        }
        assert!(!request.contains("raw-file-secret"));
        assert!(!request.contains(r#""name":"write""#));
        Some((200, answer("continued")))
    });
    assert_eq!(count, 1, "{output}");
    for expected in [
        "notes",
        "assistant> first reply",
        "Resumed",
        "inspected(read",
        "Goal: investigate",
        "Exported",
    ] {
        assert!(output.contains(expected), "{output}");
    }
    let input = format!("/delete {id}\nno\n/delete {id}\nyes\n/sessions\n/quit\n");
    let (_, output) = scripted_chat(root, input.as_bytes(), |_, _| panic!("local command"));
    assert!(
        output.contains("Deletion cancelled.") && output.contains("No saved sessions"),
        "{output}"
    );
    assert!(!path.exists());
}

#[test]
#[cfg(unix)]
fn final_step_rejects_even_a_provider_that_ignores_the_budget() {
    let d = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        d.path(),
        b"/agent build\n/steps 1\ninspect\n/usage\n/history\n/quit\n",
        |n, req| {
            if n == 1 {
                assert!(req.contains(r#""name":"write""#));
                return Some((200, tool_response(n, "tool_calls", "ls", "{}")));
            }
            assert_eq!(n, 2);
            assert!(!req.contains(r#""tools":"#) && !req.contains("tool_choice"));
            assert!(req.contains("Tool budget exhausted") && req.contains("call1"));
            Some((
                200,
                tool_response(n, "tool_calls", "write", r#"{"path":"bad","content":"x"}"#),
            ))
        },
    );
    assert_eq!(count, 2);
    assert!(
        output.contains("Tool budget exhausted") && output.contains("1 tool attempts"),
        "{output}"
    );
    assert!(output.contains("call1") && !output.contains("Apply this change"));
    assert!(!d.path().join("bad").exists());
}

#[test]
#[cfg(unix)]
fn project_guidance_is_opt_in_and_readonly_child_has_private_history() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("AGENTS.md"), "project-sentinel").unwrap();
    let (count, output) = scripted_chat(
        d.path(),
        b"before\n/instructions\nyes\nparent-sentinel\n/ask review inspect\n/history\n/instructions off\nafter\n/quit\n",
        |n, req| {
            assert_eq!(req.contains("project-sentinel"), n == 2, "{req}");
            if n == 3 || n == 4 {
                assert!(!req.contains("parent-sentinel") && !req.contains(r#""name":"write""#));
                assert!(req.contains("Review for correctness"));
                if n == 3 {
                    return Some((200, tool_response(n, "tool_calls", "ls", "{}")));
                }
                assert!(req.contains("call3"));
                return Some((200, answer("child-sentinel")));
            }
            assert!(!req.contains("child-sentinel") && !req.contains("call3"));
            Some((200, answer("done")))
        },
    );
    assert_eq!(count, 5, "{output}");
    assert!(
        output.contains("No tool receipts.") && output.contains("child-sentinel"),
        "{output}"
    );
}

#[cfg(unix)]
#[test]
fn budget_counts_batches_and_resets_on_profile_switch() {
    let d = tempfile::tempdir().unwrap();
    let (count, output) = scripted_chat(
        d.path(),
        b"/agent review\n/steps 2\n/steps 0\ninspect\n/usage\n/agent plan\n/quit\n",
        |n, req| {
            let reply = match n {
                1 => r#"{"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"ls","arguments":{}}},{"id":"b","function":{"name":"ls","arguments":{"limit":1}}}]}}]}"#.to_string(),
                2 => {
                    assert!(req.contains(r#""tools":"#) && req.contains(r#""tool_call_id":"b""#));
                    tool_response(n, "tool_calls", "ls", "{}")
                }
                3 => {
                    assert!(!req.contains(r#""tools":"#));
                    answer("verified progress")
                }
                _ => panic!("unexpected continuation"),
            };
            Some((200, reply))
        },
    );
    assert_eq!(count, 3, "{output}");
    assert!(
        output.contains("verified progress") && output.contains("3 tool attempts"),
        "{output}"
    );
    assert!(output.contains("Agent plan, tool batches per turn: 15"));
}
