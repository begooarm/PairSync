use crate::{files::*, net::*};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    net::TcpListener,
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};
use tempfile::{TempDir, tempdir_in};
fn temp() -> TempDir {
    tempdir_in(std::env::current_dir().unwrap().join("target")).unwrap()
}
fn write(dir: &Path, name: &str, data: &[u8], seconds: u64) {
    let p = dir.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, data).unwrap();
    set_time(
        &File::options().write(true).open(p).unwrap(),
        133000000000000000 + seconds * 10000000,
    )
    .unwrap();
}
fn run(a: &Path, b: &Path, c: Choice, git: bool, change: bool) -> Result<Plan> {
    session_test(a, b, c, git, change, None)?.context("No preview")
}
fn session_test(
    a: &Path,
    b: &Path,
    c: Choice,
    git: bool,
    change: bool,
    source: Option<bool>,
) -> Result<Option<Plan>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let (tx, rx) = mpsc::channel();
    let (remote_tx, remote_rx) = mpsc::channel();
    let (control, commands) = mpsc::channel();
    let (other, other_cmds) = mpsc::channel();
    let responder =
        thread::spawn(move || session(Peer::Listen(listener.accept()?.0), &remote_tx, other_cmds));
    let initiator = thread::spawn(move || session(Peer::Dial(addr), &tx, commands));
    let verify = |r: &mpsc::Receiver<Event>| -> Result<String> {
        loop {
            if let Event::Verify(_, code) = r.recv_timeout(Duration::from_secs(10))? {
                return Ok(code);
            }
        }
    };
    assert_eq!(verify(&rx)?, verify(&remote_rx)?);
    other.send(Command::Accept)?;
    other.send(Command::Folder(b.to_owned(), git, None))?;
    control.send(Command::Folder(a.to_owned(), git, source))?;
    if let Some(h) = source {
        assert!(matches!(
            remote_rx.recv_timeout(Duration::from_secs(5))?,
            Event::Connected
        ));
        assert!(
            matches!(remote_rx.recv_timeout(Duration::from_secs(5))?, Event::MirrorRequest(_,v) if v==h)
        );
        other.send(Command::Accept)?;
    }
    let mut plan = None;
    let mut preview = false;
    while let Ok(e) = rx.recv_timeout(Duration::from_secs(60)) {
        if let Event::MirrorPreview(p) = e {
            preview = true;
            assert!(p.removed.contains(&"extra/file".to_string()));
            if change {
                write(a, "edit", b"modified", 2);
            }
            control.send(Command::Accept)?;
        } else if let Event::Compared(_, p) = e {
            plan = Some(p);
            if change {
                write(a, "edit", b"modified after preview", 2);
            }
            control.send(Command::Apply(c.clone()))?;
        }
    }
    let local = initiator.join().unwrap();
    let remote = responder.join().unwrap();
    local?;
    remote?;
    ensure!(source.is_some() == preview, "Wrong preview");
    Ok(plan)
}
#[test]
fn mirror_both_directions() -> Result<()> {
    for h in [true, false] {
        let parent = temp();
        let a = parent.path().join("a");
        let b = parent.path().join("b");
        let (src, dst) = if h { (&a, &b) } else { (&b, &a) };
        write(src, "older", b"old", 1);
        write(dst, "older", b"newer", 3);
        write(src, "same-time", b"A", 1);
        write(dst, "same-time", b"B", 1);
        write(src, "build/file", b"data", 1);
        write(src, ".git/HEAD", b"head", 1);
        write(dst, "extra/file", b"trash", 1);
        write(dst, ".git/HEAD", b"local", 1);
        write(dst, "empty/node_modules/local", b"local", 1);
        write(dst, "only-local/.venv/config", b"venv", 1);
        write(src, "empty/Dist/output", b"ignored", 1);
        write(dst, "build", b"file", 1);
        write(src, "extra", b"was directory", 1);
        fs::create_dir_all(src.join("empty/nested"))?;
        let expected = scan_full(src)?;
        session_test(&a, &b, Choice::default(), false, false, Some(h))?;
        assert_eq!(scan_full(src)?, expected);
        let mut actual = scan_full(dst)?;
        assert!(actual.dirs.remove("only-local"));
        assert_eq!(actual, expected);
        assert_eq!(fs::read(dst.join(".git/HEAD"))?, b"local");
        assert_eq!(fs::read(dst.join("build"))?, b"file");
        assert_eq!(fs::read(dst.join("empty/node_modules/local"))?, b"local");
        assert_eq!(fs::read(dst.join("only-local/.venv/config"))?, b"venv");
        assert!(!dst.join("empty/Dist").exists());
        assert_eq!(fs::read_dir(parent.path())?.count(), 2);
    }
    Ok(())
}
#[test]
fn mirror_protects_local_exclusions() -> Result<()> {
    let parent = temp();
    let src = parent.path().join("src");
    let dst = parent.path().join("dst");
    write(&src, "project", b"file", 1);
    write(&dst, "project/.venv/config", b"local", 1);
    write(&dst, ".git/HEAD", b"head", 1);
    let (own, excluded) = scan_mirror(&dst)?;
    let mut incoming = scan_full(&src)?;
    let stage = Stage::full(&dst, &incoming)?;
    stage.create("project")?;
    assert!(stage.replace(&dst, &excluded).is_err());
    assert_eq!(fs::read(dst.join("project/.venv/config"))?, b"local");
    assert_eq!(fs::read(dst.join(".git/HEAD"))?, b"head");
    assert_eq!(fs::read_dir(parent.path())?.count(), 2);
    for path in [
        ".GiT",
        "node_modules",
        ".venv",
        "__pycache__",
        "dist",
        "BUILD",
    ] {
        incoming.dirs.insert(path.into());
        assert!(mirror(&incoming, &own, true).is_err());
        incoming.dirs.clear();
    }
    Ok(())
}
#[test]
fn mirror_rejects_edit_after_preview() {
    let parent = temp();
    let a = parent.path().join("a");
    let b = parent.path().join("b");
    write(&a, "extra/file", b"original", 1);
    fs::create_dir(&b).unwrap();
    assert!(session_test(&a, &b, Choice::default(), false, true, Some(false)).is_err());
    assert!(a.join("extra/file").exists() && a.join("edit").exists());
}
#[test]
fn encrypted_roundtrip() -> Result<()> {
    let (a, b) = (temp(), temp());
    let (a, b) = (a.path(), b.path());
    for (dir, t) in [(a, 1), (b, 2)] {
        write(dir, "src/пример.rs", &[t], t as u64);
        write(dir, ".env", &[t], 3 - t as u64);
        write(dir, "equal", &[t], 0);
        write(dir, ".git/HEAD", &[t], 0);
    }
    write(a, "node_modules/ignored", b"ignore", 0);
    write(b, "generated/build/ignored", b"ignore", 0);
    write(a, "пустой", b"", 1);
    write(b, "media/data", &vec![3; 200000], 1);
    write(b, "discard-pairsync-test.txt", b"demo", 0);
    let c = Choice {
        discard: ["discard-pairsync-test.txt".into()].into(),
        git_from_host: None,
    };
    let p = run(a, b, c, false, false)?;
    assert_eq!(p.same, 1);
    assert_eq!(p.changes.len(), 5);
    for d in [a, b] {
        assert_eq!(fs::read(d.join("src/пример.rs"))?, [2]);
        assert_eq!(fs::read(d.join(".env"))?, [1]);
        assert_eq!(fs::read(d.join("пустой"))?, b"");
        assert_eq!(fs::read(d.join("media/data"))?, vec![3; 200000]);
        assert!(!d.join("discard-pairsync-test.txt").exists());
    }
    assert_ne!(fs::read(a.join("equal"))?, fs::read(b.join("equal"))?);
    assert_ne!(
        fs::read(a.join(".git/HEAD"))?,
        fs::read(b.join(".git/HEAD"))?
    );
    assert!(!a.join("generated").exists() && !b.join("node_modules").exists());
    assert!(
        compare(&scan(a, false)?, &scan(b, false)?)?
            .changes
            .is_empty()
    );
    Ok(())
}
#[test]
fn git_whole() -> Result<()> {
    let (a, b) = (temp(), temp());
    write(a.path(), ".git/HEAD", b"ref: refs/heads/main", 1);
    write(a.path(), ".git/objects/ab/cd", b"demo", 1);
    fs::create_dir_all(a.path().join(".git/refs/heads"))?;
    write(b.path(), ".git/obsolete", b"old", 1);
    run(
        a.path(),
        b.path(),
        Choice {
            git_from_host: Some(true),
            ..Default::default()
        },
        true,
        false,
    )?;
    assert_eq!(scan(a.path(), true)?, scan(b.path(), true)?);
    Ok(())
}
#[test]
fn reject_changes_after_preview() {
    let (a, b) = (temp(), temp());
    write(a.path(), "edit", b"initial", 1);
    assert!(run(a.path(), b.path(), Choice::default(), false, true).is_err());
    assert!(!b.path().join("edit").exists());
}
#[test]
fn reject_ambiguous_names_and_invalid_choices() -> Result<()> {
    let tmp = temp();
    let a = scan(tmp.path(), false)?;
    write(tmp.path(), "demo", b"hello", 1);
    let mut b = scan(tmp.path(), false)?;
    let stamp = b.files.remove("demo").unwrap();
    for p in [
        "../bad",
        "/outside",
        r"C:\test",
        r"..\file",
        "NUL.txt",
        "x:y",
        "aux",
        "foo/../x",
        ".git/config",
        "dist/a",
        "file.",
    ] {
        b.files.insert(p.into(), stamp.clone());
        assert!(compare(&a, &b).is_err(), "{p}");
        b.files.clear();
    }
    b.files.insert("foo/bar".into(), stamp.clone());
    b.files.insert("FOO".into(), stamp);
    assert!(compare(&a, &b).is_err());
    let selection = Choice {
        discard: ["unlisted".into()].into(),
        ..Default::default()
    };
    assert!(actions(&compare(&a, &a)?, &selection, &a, &a).is_err());
    Ok(())
}
#[test]
#[ignore = "100 MiB transfer"]
fn large_transfer() -> Result<()> {
    let (a, b) = (temp(), temp());
    for i in 0..25 {
        let d = if i % 2 == 0 { a.path() } else { b.path() };
        write(d, &format!("data/{i}"), &vec![i; 4 * 1024 * 1024], i as u64);
    }
    run(a.path(), b.path(), Choice::default(), false, false)?;
    assert_eq!(scan(a.path(), false)?, scan(b.path(), false)?);
    Ok(())
}
