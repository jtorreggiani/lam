#![cfg(all(unix, feature = "network"))]
//! Exercise the chat's actual dispatch predicates without requiring a model.
#[path = "support/agent.rs"]
mod agent;
use std::{
    fs,
    io::Write,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Stdio},
};

fn run(root: &Path, body: &str, input: &str, compiled: bool) -> String {
    let cli = env!("CARGO_BIN_EXE_lamc");
    let source = root.parent().unwrap().join("probe.pl");
    agent::write_program(&source, &format!("probe :- {body}.\n?- probe."));
    let mut cmd = Command::new(cli);
    if compiled {
        let built = Command::new(cli).arg(&source).output().unwrap();
        assert!(built.status.success(), "{built:?}");
        cmd.arg(source.with_extension("lam"));
    } else {
        cmd.arg(source).arg("--execute");
    }
    let mut child = cmd
        .env("HOME", root)
        .env_remove("LAM_HTTP_FIREWORKS")
        .env("LAM_HTTP_RUNPOD", "rp-secret")
        .env_remove("LAM_HTTP_BRAVE")
        .env("LAM_HTTP_TEST", "test-secret")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn piped_replies_preserve_markdown_and_escape_terminal_controls() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for compiled in [false, true] {
        let output = run(
            &root,
            r#"atom_codes(Esc,[27]),atom_concat('## **hello** ',Esc,Message),
               display_reply(reply(Message,'read *note*'))"#,
            "",
            compiled,
        );
        assert!(
            output.contains("Qwen> ## **hello** \\u{1b}\nLAM> read *note*\n"),
            "{output}"
        );
        assert!(!output.contains('\x1b'));
    }
}

#[test]
fn approved_tool_calls_preserve_ids_order_and_contents() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir_all(root.join("src")).unwrap();
        let output = run(
            &root,
            r#"
            W=json([id=one,function=json([name=write_file,arguments='{"path":"src/a.txt","content":"λ"}'])]),
            E=json([id=two,function=json([name=edit_file,arguments=json([path='src/a.txt',old_text='λ',new_text='λ🙂'])])]),
            R=json([id=three,function=json([name=read_file,arguments=json([path='src/a.txt'])])]),
            run_calls(code,[W,E,R],[],Rev,[],_),
            chronological(Rev,[],[json(A),json(B),json(C)]),
            field(tool_call_id,A,one), field(tool_call_id,B,two), field(tool_call_id,C,three),
            text_field(content,C,'λ🙂'), workspace_list('.',['src/'])"#,
            "yes\nyes\n",
            compiled,
        );
        assert_eq!(output.matches("[saved]").count(), 2);
        assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "λ🙂");
    }
}

#[test]
fn only_explicit_approval_writes_and_stale_previews_fail() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let file = root.join("script");
    fs::write(&file, "old").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
    let output = run(
        &root,
        "perform(write_file,script,[content=wrong],_),
         perform(write_file,new,[content=wrong],_),
         workspace_file(script,text(old))",
        "no\n\n",
        false,
    );
    assert_eq!(output.matches("[declined]").count(), 2);
    assert!(!root.join("new").exists());
    run(
        &root,
        "perform(write_file,script,[content=wrong],_)",
        "",
        false,
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "old");
    run(
        &root,
        "workspace_file(script,Snapshot),
         workspace_write(script,Snapshot,other),
         catch(workspace_write(script,Snapshot,wrong),error(workspace_error(_),_),X=blocked),
         X==blocked, workspace_file(script,text(other))",
        "",
        true,
    );
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    run(
        &root,
        "catch(workspace_write(script,text(other),wrong),error(workspace_error(_),_),X=blocked),
         X==blocked",
        "",
        false,
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "other");
}

#[test]
fn untrusted_paths_and_ambiguous_edits_cannot_modify_files() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let outside = d.path().join("secret");
    fs::write(&outside, "secret").unwrap();
    symlink(&outside, root.join("link")).unwrap();
    symlink(d.path(), root.join("parent")).unwrap();
    fs::hard_link(&outside, root.join("alias")).unwrap();
    fs::write(root.join(".env"), "secret").unwrap();
    fs::write(root.join("blob"), [0, 1, 2]).unwrap();
    fs::write(root.join("large"), vec![b'a'; 65537]).unwrap();
    for path in [
        "../secret",
        "/etc/hosts",
        "link",
        "parent/secret",
        "alias",
        ".env",
        ".git/config",
        ".gitignore/secret",
        ".private/.gitignore",
        "blob",
        "large",
    ] {
        run(
            &root,
            &format!(
                "catch(workspace_file('{path}',_),error(workspace_error(_),_),X=blocked),
                 X==blocked,
                 catch(workspace_write('{path}',missing,wrong),error(workspace_error(_),_),Y=blocked),
                 Y==blocked"
            ),
            "",
            false,
        );
    }
    run(
        &root,
        "catch(atom_replace_once(aaa,aa,x,_),error(domain_error(unique_substring,_),_),X=blocked),
         X==blocked,
         run_calls(code,[json([id=a,function=json([name=halt,arguments=json([path=x])])])],[],[json(T)],[],_),
         text_field(content,T,'Error: invalid tool or arguments')",
        "",
        true,
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}

#[test]
fn gitignore_is_an_editable_file_but_never_a_directory_or_link() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(".gitignore"), "target").unwrap();
        symlink("../.gitignore", root.join("src/.gitignore")).unwrap();
        let output = run(
            &root,
            r#"
            perform(read,'.gitignore',[],target),
            perform(edit,'.gitignore',[edits=[json([oldText=target,newText=scratch])]],_),
            perform(grep,'.gitignore',[pattern=scratch],Matches),writeln(Matches),
            catch(workspace_file('src/.gitignore',_),error(workspace_error(_),_),X=blocked), X==blocked,
            R=json([id=r,function=json([name=read,arguments='{"path":".env"}'])]),
            run_calls(code,[R],[],_,[],Events),
            finish_turn(compact,Events,'',Reply),display_reply(Reply)
            "#,
            "yes\n",
            compiled,
        );
        assert_eq!(
            fs::read_to_string(root.join(".gitignore")).unwrap(),
            "scratch"
        );
        assert!(output.contains(".gitignore:1: scratch"), "{output}");
        assert!(
            output.contains(r#"Tool failed. Error: read ".env" (restricted path)"#),
            "{output}"
        );
    }
}

#[test]
fn search_and_read_are_bounded_and_workspace_relative() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir_all(root.join("src/skip")).unwrap();
    fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
    fs::write(root.join("src/.gitignore"), "skip/\n").unwrap();
    fs::write(root.join("src/a.txt"), "first\nB.lue\nlast\n").unwrap();
    fs::write(root.join("src/b.rs"), "B.lue\n").unwrap();
    fs::write(root.join("large"), "x\n".repeat(50000) + "last line").unwrap();
    for name in ["ignored.txt", "src/skip/hide.txt", ".secret", "token.pem"] {
        fs::write(root.join(name), "B.lue private").unwrap();
    }
    let outside = d.path().join("outside");
    fs::write(&outside, "B.lue private").unwrap();
    symlink(d.path(), root.join("loop")).unwrap();
    symlink(&outside, root.join("link.txt")).unwrap();
    fs::hard_link(&outside, root.join("double")).unwrap();
    for compiled in [false, true] {
        let output = run(
            &root,
            r#"
            perform(ls,'.',[limit=1],Ls),writeln(Ls),
            invoke(readonly,[name=find,arguments='{"pattern":"**/*.txt"}'],F),writeln(F),
            perform(grep,'.',[pattern='b.lue',literal= @(true),ignoreCase= @(true),context=1,glob='*.txt'],G),writeln(G),
            perform(grep,'src/a.txt',[pattern='^B'],One),writeln(One),
            perform(grep,'.',[pattern='private'],None),writeln(None),
            perform(read,'large',[offset=50001,limit=1],'last line'),
            perform(read,'src/a.txt',[limit=1],Page),writeln(Page),
            catch(perform(read,'link.txt',[],_),error(workspace_error(_),_),X=blocked),X==blocked,
            catch(perform(find,'..',[pattern='*'],_),error(workspace_error(_),_),Y=blocked),Y==blocked,
            catch(perform(grep,'.',[pattern='['],_),error(workspace_error(_),_),Z=blocked),Z==blocked
        "#,
            "",
            compiled,
        );
        assert!(output.contains("[Showing 1 of"), "{output}");
        assert!(output.contains("[find] .\nsrc/a.txt\n\n"), "{output}");
        assert!(
            output.contains("src/a.txt-1- first\nsrc/a.txt:2: B.lue\nsrc/a.txt-3- last"),
            "{output}"
        );
        assert!(output.contains("No matches."), "{output}");
        assert!(!output.contains("private"), "{output}");
        assert!(output.contains("use offset=2"), "{output}");
    }
    run(&root, "perform(edit,large,[edits=[json([oldText='last line',newText=updated])]],_),perform(read,large,[offset=50001],updated)", "yes\n", true);
    assert_eq!(
        fs::read_to_string(root.join("large")).unwrap(),
        "x\n".repeat(50000) + "updated"
    );
}

#[test]
fn grouped_edits_validate_the_original_and_prompt_once() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let out = run(
        &root,
        r#"
        perform(write,'rejected/a.txt',[content=cancel],_),
        perform(write,'new/sub/a.txt',[content='one two three'],_),
        invoke(code,[name=edit,arguments='{"path":"new/sub/a.txt","edits":[{"oldText":"two","newText":"one"},{"oldText":"one","newText":"two"}]}'],_),
        catch(perform(edit,'new/sub/a.txt',[edits=[json([oldText=two,newText=x]),json([oldText='two one',newText=y])]],_),error(domain_error(non_overlapping_edits,_),_),X=blocked), X==blocked,
        catch(workspace_write('bad/../x',missing,wrong),error(workspace_error(_),_),Y=blocked),Y==blocked
    "#,
        "no\nyes\nyes\n",
        true,
    );
    assert_eq!(out.matches("Type yes").count(), 3);
    assert_eq!(out.matches("[saved]").count(), 2);
    assert!(!root.join("rejected").exists());
    assert!(!root.join("bad").exists());
    assert_eq!(
        fs::read_to_string(root.join("new/sub/a.txt")).unwrap(),
        "two one three"
    );
}

#[test]
fn model_presets_load_as_data_and_use_the_existing_switch_policy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let config = root.join(".lam/agent/models.json");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    for compiled in [false, true] {
        fs::write(&config, r#"{"models":{
            "dev":{"provider":"runpod","endpointId":"pod-123","model":"org/test","contextWindow":65536,"maxTokens":8192},
            "flash":{"provider":"fireworks","model":"accounts/fireworks/models/glm-5p3-flash","contextWindow":8192}
        }}"#).unwrap();
        let output = run(
            &root,
            r#"load_presets, preset(flash,_,8192,16384), pick_model(old,old), switch_model(flash,old,old),
               switch_model(dev,old,session(65536,_,memory([],[]))),
               response_budget(65536,auto,8192), pick_model(same,same), writeln(ok)"#,
            "yes\n",
            compiled,
        );
        assert!(
            output.contains("key missing") && output.contains("* dev · RunPod · org/test"),
            "{output}"
        );
        assert!(output.contains("ok") && !output.contains("rp-secret") && !output.contains('\x1b'));

        fs::write(&config, r#"{"models":{"good":{"provider":"fireworks","model":"demo"},"bad":{"provider":"runpod","endpointId":"../escape","model":"bad"}}}"#).unwrap();
        let output = run(
            &root,
            "load_presets, presets([]), selected(local), writeln(ok)",
            "",
            compiled,
        );
        assert!(
            output.contains("Cannot load") && output.contains("ok"),
            "{output}"
        );
    }
}

#[test]
fn model_selection_validates_deployments_and_preserves_state_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for compiled in [false, true] {
        let output = run(
            &root,
            r#"response_budget(131072,auto,8192), response_budget(8192,auto,2048),
               response_budget(8192,16384,4096),
               model_choice('fireworks accounts/test',remote(fireworks,'https://api.fireworks.ai/inference/v1/chat/completions','accounts/test')),
               \+ model_choice('runpod ../other model',_),
               \+ model_choice('runpod id?override model',_),
               \+ model_choice('runpod missing-model',_),
               switch_model('fireworks accounts/test',previous,previous), selected(local),
               switch_model('runpod pod-123 org/test',previous,session(32768,_,memory([],[]))),
               selected(remote(runpod,'https://api.runpod.ai/v2/pod-123/openai/v1/chat/completions','org/test')),
               active_model('RunPod','org/test'), response_budget(32768,auto,2048), writeln(ok)"#,
            "yes\n",
            compiled,
        );
        assert!(
            output.contains("FIREWORKS_API_KEY") && output.contains("ok"),
            "{output}"
        );
        assert!(!output.contains("rp-secret"));
    }
}

#[test]
fn extensions_check_names_arguments_and_credentials_before_approval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for compiled in [false, true] {
        let output = run(
            &root,
            r#"check_extensions, extension_tools(code, []),
               catch(unique_extensions([x,x]), duplicate_tool(x), write(duplicate)),
               extension_request(web_search,[query=lam],lam,brave_search(lam,5)),
               \+ extension_request(web_search,[query=lam,count=11],_,_),
               \+ invoke(code,[name=web_search,arguments=json([query=lam])],_),
               writeln(ok)"#,
            "",
            compiled,
        );
        assert!(
            output.contains("duplicateok") && !output.contains("approve"),
            "{output}"
        );
    }
}

#[test]
fn chat_includes_project_context_and_describes_git_only_when_available() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for mode in ["readonly", "code"] {
        let output = run(
            &root,
            &format!(
                "system_message({mode},Tools,json(Fields)),text_field(content,Fields,Prompt),
                 writeln(Prompt),json_encode(Tools,Json),writeln(Json)"
            ),
            "",
            false,
        );
        let (prompt, tools) = output.split_once('\n').unwrap();
        for context in [
            "LAM Agent",
            "Logic Abstract Machine",
            "LAM repository root",
            "languages/prolog/examples/agent/README.md",
            "active tool definitions",
            "crates/lam-core/",
            "languages/prolog/",
            "languages/datalog/",
            "SPECIFICATION.md",
        ] {
            assert!(prompt.contains(context), "missing {context} in {prompt}");
        }
        assert!(!prompt.contains("NETWORK.md"));
        assert!(!prompt.contains("web_search"));
        assert_eq!(prompt.contains("Read-only mode"), mode == "readonly");
        for inspection in ["ls", "find", "grep", "read"] {
            assert!(tools.contains(&format!(r#""name":"{inspection}""#)));
        }
        for change in ["write", "edit", "move"] {
            assert_eq!(
                tools.contains(&format!(r#""name":"{change}""#)),
                mode == "code"
            );
        }
        let enabled = mode == "code" && cfg!(feature = "agent");
        assert_eq!(tools.contains(r#""name":"bash""#), enabled);
        for command in ["git add", "git commit"] {
            assert_eq!(prompt.contains(command), enabled, "{prompt}");
            assert_eq!(tools.contains(command), enabled, "{tools}");
        }
    }
}

#[test]
fn read_only_mode_limits_schemas_and_dispatch_including_legacy_calls() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let out = run(
        &root,
        r#"
        tools(readonly,Tools),json_encode(Tools,S),writeln(S),
        W=json([id=w,function=json([name=write_file,arguments=json([path=x,content=y])])]),
        B=json([id=b,function=json([name=bash,arguments=json([command='touch x'])])]),
        run_calls(readonly,[W,B],[],[json(T2),json(T1)],[],_),
        text_field(content,T1,'Error: read_only_mode'),text_field(content,T2,'Error: read_only_mode')
    "#,
        "yes\nrun\n",
        false,
    );
    for name in ["read", "ls", "grep", "find"] {
        assert!(out.contains(&format!("\"name\":\"{name}\"")));
    }
    for blocked in ["bash", "write", "edit", "Type yes", "Type run"] {
        assert!(!out.contains(blocked), "{out}");
    }
    assert!(!root.join("x").exists());
}

#[cfg(not(feature = "agent"))]
#[test]
fn network_only_build_does_not_offer_or_run_shell() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let out = run(
        &root,
        r#"
        tools(code,Tools),json_encode(Tools,S),writeln(S),
        B=json([id=b,function=json([name=bash,arguments=json([command='touch x'])])]),
        run_calls(code,[B],[],[json(T)],[],_),text_field(content,T,'Error: invalid tool or arguments')
    "#,
        "run\n",
        true,
    );
    assert!(!out.contains("bash"));
    assert!(!root.join("x").exists());
}

#[cfg(feature = "agent")]
#[test]
fn bash_requires_separate_consent_and_reports_status_tail_and_timeout() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let out = run(
        &root,
        r#"
        invoke(code,[name=bash,arguments=json([command='touch declined'])],_),
        invoke(code,[name=bash,arguments=json([command='echo out; echo err >&2; exit 7'])],R),writeln(R),
        invoke(code,[name=bash,arguments=json([command='sleep 4; touch late',timeout=1])],T),writeln(T),
        http_credential('TEST'), shell_capture('test -z "$LAM_HTTP_TEST"',10,0,_),
        shell_capture('yes data | head -n 30000; echo tail',10,0,Text),
        atom_length(Text,N),N < 52000,writeln(Text)
    "#,
        "yes\nrun\nrun\n",
        true,
    );
    assert!(out.contains("[declined]"));
    assert!(!root.join("declined").exists());
    assert!(out.contains("Exit status: 7\nout\nerr"));
    assert!(out.contains("Exit status: timeout"));
    assert!(out.contains("[Earlier output truncated]"));
    assert!(out.contains("\ntail\n"));
    assert!(!root.join("late").exists());
}

#[test]
fn file_focus_uses_latest_relevant_receipt_and_invalidates_after_shell() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for compiled in [false, true] {
        run(
            &root,
            r#"
            Reads=[receipt(b,inspected(read,other)),receipt(a,inspected(read,note))],
            focus_evidence(Reads,note,json([id=a,event=read])),
            focus_evidence(Reads,absent,unknown),
            Moves=[receipt(c,moved(note,dest))|Reads],
            focus_evidence(Moves,note,json([id=c,event=moved_from])),
            focus_evidence(Moves,dest,json([id=c,event=moved_to])),
            Shell=[receipt(d,ran(cmd,1))|Moves],
            focus_evidence(Shell,note,json([id=d,event=shell_may_have_changed_files])),
            focus_evidence([receipt(e,inspected(read,note))|Shell],note,json([id=e,event=read]))
            "#,
            "",
            compiled,
        );
    }
}

#[test]
fn memories_persist_pin_deterministically_and_require_consent() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let out = run(
        &root,
        r#"
        load_memories,
        memory_command('/remember prefers answers in French | What language should replies use?'),
        memory_command('/remember rule deploy: run the smoke suite first'),
        memory_pins('time to DEPLOY now',[],P1),json_encode(P1,S1),writeln(S1),
        memory_pins('hello',[],P2),json_encode(P2,S2),writeln(S2)
        "#,
        "",
        false,
    );
    assert!(out.contains("Remembered [1] as fact."), "{out}");
    assert!(out.contains("Remembered [2] as rule scoped to deploy."), "{out}");
    let mut encoded = out.lines().filter(|l| l.starts_with("[{"));
    let (deploy, plain) = (encoded.next().unwrap(), encoded.next().unwrap());
    // The index is content-free: an unscoped fact shows only its hint, and
    // the scoped rule loads in full exactly when the request mentions its
    // topic, otherwise appearing as a body-free pointer.
    for pins in [deploy, plain] {
        assert!(pins.contains("[1] fact: What language should replies use?"), "{pins}");
        assert!(!pins.contains("French"), "{pins}");
        assert!(pins.contains("recall tool"), "{pins}");
        assert!(pins.contains("user-approved"), "{pins}");
    }
    assert!(deploy.contains("[2] run the smoke suite first"), "{deploy}");
    assert!(plain.contains("[2] rule(deploy)"), "{plain}");
    assert!(!plain.contains("smoke suite"), "{plain}");
    // A fresh process reloads the store; the remember tool needs typed consent
    // and readonly mode cannot reach it at all.
    let out = run(
        &root,
        r#"
        load_memories,
        D=json([id=d,function=json([name=remember,arguments=json([kind=fact,text=rejected])])]),
        run_calls(code,[D],[],[json(T1)],[],_),text_field(content,T1,'User declined. Do not retry this action.'),
        R=json([id=r,function=json([name=remember,arguments=json([kind=fact,text='works at Acme'])])]),
        run_calls(code,[R],[],[json(T2)],[],[record(_,remembered(3))]),
        text_field(content,T2,'Saved memory [3]. It is pinned on applicable turns.'),
        B=json([id=b,function=json([name=remember,arguments=json([kind=rule,text=blocked])])]),
        run_calls(readonly,[B],[],[json(T3)],[],_),text_field(content,T3,'Error: read_only_mode'),
        memory_command('/forget 1'),
        invoke(readonly,[name=recall,arguments=json([])],Out),writeln(Out),
        invoke(readonly,[name=recall,arguments=json([id=2])],One),writeln(One),
        invoke(readonly,[name=recall,arguments=json([topic='Acme'])],Acme),writeln(Acme),
        invoke(readonly,[name=recall,arguments=json([id=9])],'No stored memories match. Use recall without arguments to list all.')
        "#,
        "no\nyes\n",
        false,
    );
    assert!(out.contains("Forgot memory [1]."), "{out}");
    assert!(out.contains("[3] fact: works at Acme"), "{out}");
    assert!(out.contains("[recall] all (2 found)"), "{out}");
    assert!(out.contains("[recall] id 2 (1 found)"), "{out}");
    assert!(out.contains("[recall] search Acme (1 found)"), "{out}");
    assert!(out.contains("[2] rule scoped to deploy: run the smoke suite first"), "{out}");
    assert!(out.contains("[declined]"), "{out}");
    // Startup loading is silent; /memories is the only listing.
    let out = run(&root, "load_memories,memory_command('/memories')", "", false);
    assert!(!out.contains("Loaded"), "{out}");
    assert!(out.contains("[2] rule scoped to deploy — run the smoke suite first"), "{out}");
    assert!(out.contains("[3] fact — works at Acme"), "{out}");
    assert!(!out.contains("French") && !out.contains("rejected"), "{out}");
    // Provenance stamps persist, in-place updates keep the creation stamp,
    // a forgotten top id is never reused, and a mistyped update id stores
    // nothing instead of a junk fact.
    assert!(out.contains("[3] fact — works at Acme (added 2") && out.contains("session unsaved"), "{out}");
    let out = run(
        &root,
        r#"
        load_memories,
        memory_command('/remember 3: works at Initech now'),
        memory_command('/remember 9: typo'),
        memory_command('/forget 3'),
        memory_command('/remember replacement'),
        memory_command('/memories')
        "#,
        "",
        false,
    );
    assert!(out.contains("Updated memory [3]."), "{out}");
    assert!(out.contains("No memory [9] to update."), "{out}");
    assert!(out.contains("Remembered [4] as fact."), "{out}");
    assert!(out.contains("[4] fact — replacement (added 2"), "{out}");
    assert!(!out.contains("typo") || out.contains("No memory [9]"), "{out}");
    let out = run(&root, "load_memories,memory_command('/memories')", "", false);
    assert!(out.contains("[4] fact — replacement"), "{out}");
    assert!(!out.contains("Initech"), "{out}");
    // The model deletes through the forget tool with the same consent gate:
    // declined leaves the entry, approval erases it permanently.
    let out = run(
        &root,
        r#"
        load_memories,
        F=json([id=f,function=json([name=forget,arguments=json([id=4])])]),
        run_calls(code,[F],[],[json(T1)],[],_),
        text_field(content,T1,'User declined. Do not retry this action.'),
        G=json([id=g,function=json([name=forget,arguments=json([id=4])])]),
        run_calls(code,[G],[],[json(T2)],[],[record(_,forgotten(4))]),
        text_field(content,T2,'Deleted memory [4]. Its id will not be reused.'),
        invoke(code,[name=forget,arguments=json([id=4])],'Error: no stored memory has that id. Use recall to list ids.')
        "#,
        "no\nyes\n",
        false,
    );
    assert!(out.contains("Forget fact [4]: replacement"), "{out}");
    let out = run(&root, "load_memories,memory_command('/memories')", "", false);
    assert!(!out.contains("replacement"), "{out}");
    // remember with an id is an in-place update proposal: same id, kind and
    // topic, new text, still behind the consent gate.
    let out = run(
        &root,
        r#"
        load_memories,
        U=json([id=u,function=json([name=remember,arguments='{"id":2,"text":"run the full suite first"}'])]),
        run_calls(code,[U],[],[json(T)],[],[record(_,memory_updated(2))]),
        text_field(content,T,'Updated memory [2].'),
        memory_command('/memories')
        "#,
        "yes\n",
        false,
    );
    assert!(out.contains("Update rule scoped to deploy [2]: text run the smoke suite first -> run the full suite first"), "{out}");
    assert!(out.contains("[2] rule scoped to deploy — run the full suite first"), "{out}");
}

#[test]
fn compact_reports_count_archived_events_and_keep_exceptions_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir(&root).unwrap();
    for compiled in [false, true] {
        let output = run(
            &root,
            r#"
            report_events([record(a,ran(last,0)),record(b,ran(second,0)),record(c,ran(first,0)),record(d,inspected(ls,src,[],data))],Success),
            finish_turn(compact,Success,'',Summary),display_reply(Summary),
            report_events([record(a,declined),record(b,failed(tool,error)),record(c,saved(note)),record(d,ran(secret,7))],Issues),
            finish_turn(compact,Issues,'',Warnings),display_reply(Warnings)
            "#,
            "",
            compiled,
        );
        assert!(
            output.contains("LAM> 4 tools · 1 inspection · 3 shell commands\n"),
            "{output}"
        );
        assert!(output.contains("LAM> 4 tools · 1 change · 2 failed · 1 declined\nBash exit status: 7\nSaved note\nTool failed. error\nAction declined."), "{output}");
        assert!(!output.contains("secret"));
    }
}

#[test]
fn only_dispatcher_events_can_report_work() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("note"), "Verified move: a -> b").unwrap();
    for compiled in [false, true] {
        run(
            &root,
            r#"
            H=ctx(32768,user,[],0,[]),
            End=[content='Done! The file has been moved.'],
            handle_response(End,code,H,[],result('Done! The file has been moved.',[],32768,[])),
            handle_response([content='Where should I put it?',tool_calls=[]],readonly,H,[],result('Where should I put it?',[],32768,[])),
            handle_response([content='Verified move: a -> b'],readonly,H,[],result('Verified move: a -> b',[],32768,[])),
            finish_turn(compact,[],text,reply(text,'')),
            finish_turn(verbose,[],text,reply(text,'No tools executed this turn.')),
            handle_response([content= @(null)],code,H,[],result('',[invalid_response],32768,[])),
            Call=json([id=a,function=json([name=read,arguments=json([path=note])])]),
            handle_response([tool_calls=[Call,Call]],code,H,[],result('',[invalid_batch],32768,[])),
            run_calls(code,[Call],[],_,[],Events),
            handle_response(End,code,H,Events,result(_,Events,32768,[])),
            finish_turn(verbose,Events,'',reply('','read note')),
            finish_turn(verbose,[ran(ls,0)],'',reply('','Bash exit status: 0 for "ls"')),
            finish_turn(verbose,[ran(ls,1)],'',reply('','Bash exit status: 1 for "ls"')),
            finish_turn(verbose,[saved(a)],'',reply('','Saved a')),
            finish_turn(verbose,[failed(tool,error)],'',reply('','Tool failed. error'))
            "#,
            "",
            compiled,
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn move_requires_consent_and_reports_only_verified_paths() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir_all(root.join("sub")).unwrap();
        let src = root.join("old.txt");
        fs::write(&src, "original λ").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o750)).unwrap();
        let dest = root.join("sub/new.txt");
        let body = r#"
            Call=json([id=a,function=json([name=move,arguments='{"path":"old.txt","destination":"sub/new.txt"}'])]),
            run_calls(code,[Call],[],_,[],Events),
            finish_turn(compact,Events,'',Reply),display_reply(Reply)
        "#;
        let denied = run(&root, body, "no\n", compiled);
        assert!(denied.contains("[declined]"));
        assert!(!denied.contains("[moved]"));
        assert!(src.exists() && !dest.exists());
        let out = run(&root, body, "yes\n", compiled);
        assert!(
            out.contains("Verified move: old.txt -> sub/new.txt"),
            "{out}"
        );
        assert_eq!(out.matches("Type yes").count(), 1);
        assert!(!src.exists());
        assert_eq!(fs::read_to_string(&dest).unwrap(), "original λ");
        assert_eq!(
            fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
            0o750
        );
    }
}

#[test]
fn moves_reject_unsafe_paths_conflicts_stale_previews_and_readonly_mode() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("source"), "text").unwrap();
    fs::write(root.join("taken"), "keep").unwrap();
    symlink(d.path(), root.join("link")).unwrap();
    run(
        &root,
        r#"
        catch(workspace_move(source,taken,text),error(workspace_error(_),_),A=blocked),A==blocked,
        catch(workspace_move(source,new,stale),error(workspace_error(_),_),B=blocked),B==blocked,
        catch(workspace_move(source,'link/out',text),error(workspace_error(_),_),C=blocked),C==blocked,
        catch(workspace_move(source,'../out',text),error(workspace_error(_),_),D=blocked),D==blocked,
        catch(workspace_move(source,'.env',text),error(workspace_error(_),_),E=blocked),E==blocked,
        catch(invoke(readonly,[name=move,arguments=json([path=source,destination=new])],_),read_only_mode,F=blocked),F==blocked
    "#,
        "yes\n",
        false,
    );
    assert_eq!(fs::read_to_string(root.join("source")).unwrap(), "text");
    assert_eq!(fs::read_to_string(root.join("taken")).unwrap(), "keep");
    assert!(
        !root.join("new").exists() && !root.join(".env").exists() && !d.path().join("out").exists()
    );
}

#[test]
fn session_journal_rejects_stale_writers_and_preserves_interrupted_turns() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let output = run(
            &root,
            r#"new_session(8192,H), checkpoint(H), journal(Id,Rev,_),
               record_input('inspect this',H), record_tool(ran('secret command',signal(9))),
               catch(journal_delete(sessions,Id,Rev),_,Rejected=yes), Rejected==yes,
               catch(journal_update(sessions,Id,Rev,json([]),json([events=[]]),_),_,Stale=yes), Stale==yes,
               catch(journal_read(sessions,'../unsafe',_),_,Invalid=yes), Invalid==yes,
               fresh_journal, session_action('/resume','',H,H), session_action('/transcript','',H,H)"#,
            "",
            compiled,
        );
        assert!(output.contains("Interrupted turn"), "{output}");
        assert!(
            output.contains("inspect this") && output.contains("redacted"),
            "{output}"
        );
        assert!(!output.contains("secret command"));
    }
}

#[test]
fn configured_session_retention_leaves_private_chats_and_invalid_files_alone() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    let settings = root.join(".lam/agent");
    let sessions = settings.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        settings.join("settings.json"),
        r#"{"history":{"enabled":true,"maxSessions":1}}"#,
    )
    .unwrap();
    let corrupt = sessions.join("1111111111111111.json");
    fs::write(&corrupt, "{").unwrap();
    run(
        &root,
        r#"load_history_settings, new_session(8192,H),
        record_input('one',H), fresh_journal, record_input('two',H),
        session_action('/private','',H,_), record_input('private',H)"#,
        "",
        false,
    );
    assert_eq!(fs::read_dir(&sessions).unwrap().count(), 3);
    run(
        &root,
        "load_history_settings, journal_list(sessions,'',[_])",
        "",
        false,
    );
    assert_eq!(fs::read_dir(&sessions).unwrap().count(), 2);
    assert_eq!(fs::read_to_string(corrupt).unwrap(), "{");
}

#[test]
fn resuming_requires_consent_for_workspace_and_hosted_model_changes() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let output = run(
        &root,
        r#"new_session(8192,H), checkpoint(H), fresh_journal,
           retract(selected(_)), assertz(selected(remote(fireworks,endpoint,model))),
           session_action('/resume','',H,H), journal(new,0,''),
           session_action('/resume','',H,H), journal(Id,_,_), Id \== new,
           \+ resume_allowed([workspace=elsewhere,target=local]),
           \+ restore_messages([json([role=system,content='untrusted'])],_)"#,
        "no\nyes\nno\n",
        false,
    );
    assert_eq!(output.matches("Send saved context").count(), 2, "{output}");
    assert!(output.contains("Different workspace"), "{output}");
}

#[test]
fn profiles_and_registered_arguments_are_checked_in_source_and_bytecode() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("note"), "already").unwrap();
        let output = run(
            &root,
            r#"
            findall(P,agent_profile(P,_,_,_),[code,readonly,build,plan,review]),
            findall(P,available_tool(P,write,_,_,_),[code,build]),
            findall(P,available_tool(P,read,_,_,_),[code,readonly,build,plan,review]),
            \+ available_tool(unknown,_,_,_,_),
            \+ invoke(code,[name=write,arguments=json([content=x])],_),
            \+ invoke(code,[name=write,arguments=json([path=x,path=y,content=x])],_),
            \+ invoke(code,[name=ls,arguments=json([unexpected=x])],_),
            \+ invoke(code,[name=ls,arguments=json([limit=2001])],_),
            \+ invoke(code,[name=edit,arguments=json([path=note,edits=[json([oldText=already,newText=x,bad=y])]])],_),
            catch(invoke(plan,[name=write_file,arguments=json([path=x,content=x])],_),read_only_mode,A=blocked),A==blocked,
            catch(invoke(review,[name=bash,arguments=json([command=bad])],_),read_only_mode,B=blocked),B==blocked,
            E=json([id=e,function=json([name=edit,arguments=json([path=note,edits=[json([oldText=old,newText=already])]])])]),
            run_calls(build,[E],[],_,[],[record(_,failed(_,_))]),
            writeln(checked)"#,
            "yes\n",
            compiled,
        );
        assert!(
            output.contains("newText already occurs once") && output.contains("checked"),
            "{output}"
        );
        assert!(!output.contains("approve") && !root.join("x").exists());
        assert_eq!(fs::read_to_string(root.join("note")).unwrap(), "already");
    }
}

#[test]
fn observers_see_one_redacted_event_per_completed_tool() {
    for compiled in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let output = run(
            &root,
            r#"W=json([id=w,function=json([name=write,arguments=json([path=note,content=private])])]),
               run_calls(code,[W],[],_,[],[record(_,saved(note))]),
               tool_event(s,ran(secret,7)),tool_event(f,failed(secret,private)),
               turn_usage(0,0,3).
               :- multifile agent_observer/1.
               agent_observer(audit).
               audit(Event) :- write(event),writeln(Event)"#,
            "yes\n",
            compiled,
        );
        assert_eq!(output.matches("[saved]").count(), 1, "{output}");
        let normalized = output.replace(' ', "");
        let events: Vec<_> = normalized
            .lines()
            .filter(|line| line.contains("eventtool_"))
            .collect();
        assert_eq!(events.len(), 4, "{output}");
        assert!(events[0].contains("requested(w,write)"), "{output}");
        assert!(events[1].contains("saved(note)"));
        assert!(events[2].contains("ran(redacted,7)"));
        assert!(events[3].contains("failed(redacted)"));
        assert!(!events.join("").contains("private"));
    }
}
