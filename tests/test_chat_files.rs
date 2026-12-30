#![cfg(all(unix, feature = "network"))]
//! Exercise the chat's actual dispatch predicates without requiring a model.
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
    fs::write(
        &source,
        format!(
            "{}\nprobe :- {body}.\n?- probe.\n",
            include_str!("../examples/network/chat.pl")
        ),
    )
    .unwrap();
    let mut cmd = Command::new(cli);
    if compiled {
        let built = Command::new(cli).arg(&source).output().unwrap();
        assert!(built.status.success(), "{built:?}");
        cmd.arg(source.with_extension("lam"));
    } else {
        cmd.arg(source).arg("--execute");
    }
    let mut child = cmd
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
            run_calls([W,E,R],[],Rev,8,5),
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
         run_calls([json([id=a,function=json([name=halt,arguments=json([path=x])])])],[],[json(T)],1,0),
         text_field(content,T,'Error: invalid tool or arguments')",
        "",
        true,
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}
