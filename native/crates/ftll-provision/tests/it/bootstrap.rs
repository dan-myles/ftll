//! The setup script, run for real by bash in a throwaway folder against a loopback server: it
//! installs a release whose hash matches the pin and joins with the pairing link without printing
//! it, and it refuses a tampered FTLL release or OpenCode package before running anything.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use base64::Engine;
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256, Sha512};

use ftll_provision::bootstrap::{self, Artifact, Check, Layout, PairingLink, Pins, exit};

const LINK: &str = "ftll://pair/one-use-SECRETLINK";

/// Serves `files` by path on loopback.
async fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files = Arc::new(files);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let files = files.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let files = files.clone();
                    async move {
                        let found = files.iter().find(|(path, _)| *path == request.uri().path());
                        let response = match found {
                            Some((_, bytes)) => Response::new(Full::new(Bytes::from(bytes.clone()))),
                            None => Response::builder()
                                .status(404)
                                .body(Full::new(Bytes::new()))
                                .unwrap(),
                        };
                        Ok::<_, std::convert::Infallible>(response)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

fn tarball(dir: &Path, name: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let root = dir.join(format!("{name}-src"));
    for (path, body) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, body).unwrap();
        Command::new("chmod").arg("755").arg(&path).status().unwrap();
    }
    let out = dir.join(format!("{name}.tar.gz"));
    let top: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&out)
        .arg("-C")
        .arg(&root)
        .args(&top)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read(out).unwrap()
}

const FAKE_FTLL: &str = "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$FTLL_DATA_DIR/joined\"\n";
const FAKE_OPENCODE: &str = "#!/bin/sh\necho opencode v2.4.6\n";

fn run(script: &str, home: &Path) -> (i32, String) {
    let mut child = Command::new("bash")
        .arg("-s")
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap())
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installs_only_what_was_pinned() {
    let dir = tempfile::tempdir().unwrap();
    let ftll = tarball(dir.path(), "ftll", &[("ftll", FAKE_FTLL)]);
    let opencode = tarball(dir.path(), "oc", &[("package/bin/opencode", FAKE_OPENCODE)]);
    let tampered = tarball(
        dir.path(),
        "evil",
        &[("ftll", "#!/bin/sh\ntouch \"$FTLL_DATA_DIR/pwned\"\n")],
    );
    let base = serve(vec![
        ("/ftll.tar.gz", ftll.clone()),
        ("/evil.tar.gz", tampered),
        ("/oc.tgz", opencode.clone()),
        (
            "/oc-evil.tgz",
            tarball(
                dir.path(),
                "oc-evil",
                &[("package/bin/opencode", "#!/bin/sh\necho opencode v2.4.60\n")],
            ),
        ),
    ])
    .await;

    let pins = |ftll_path: &str, oc_path: &str| Pins {
        ftll_version: "v0.1.0".into(),
        ftll: Artifact {
            url: format!("{base}{ftll_path}"),
            check: Check::Sha256(format!("{:x}", Sha256::digest(&ftll))),
        },
        opencode_version: "2.4.6".into(),
        opencode: Artifact {
            url: format!("{base}{oc_path}"),
            check: Check::Sha512Integrity(format!(
                "sha512-{}",
                base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&opencode))
            )),
        },
        protocols: "=http".into(),
    };
    let layout = |home: &Path| Layout {
        user: "nobody".into(),
        data_dir: home.join("ftll-data").to_str().unwrap().into(),
        bin_dir: home.join("bin").to_str().unwrap().into(),
        service: false,
    };

    // As pinned: installed, joined with the link, the link never printed.
    let home = dir.path().join("good");
    std::fs::create_dir_all(&home).unwrap();
    let script = bootstrap::script(
        &pins("/ftll.tar.gz", "/oc.tgz"),
        &PairingLink::new(LINK),
        "boat-1",
        &layout(&home),
    )
    .unwrap();
    let (code, output) = tokio::task::spawn_blocking({
        let (script, home) = (script.to_string(), home.clone());
        move || run(&script, &home)
    })
    .await
    .unwrap();
    assert_eq!(code, 0, "{output}");
    assert!(!output.contains("SECRETLINK"), "the link was printed: {output}");
    let joined = std::fs::read_to_string(home.join("ftll-data/joined")).unwrap();
    assert_eq!(
        joined.lines().take(4).collect::<Vec<_>>(),
        vec!["join", LINK, "--name", "boat-1"]
    );
    assert!(home.join("bin/opencode").exists());

    // OpenCode reporting another version than pinned ("opencode v2.4.6" against "2.4"): refused
    // before pairing.
    let home = dir.path().join("version");
    std::fs::create_dir_all(&home).unwrap();
    let mut other = pins("/ftll.tar.gz", "/oc.tgz");
    other.opencode_version = "2.4".into();
    let script = bootstrap::script(&other, &PairingLink::new(LINK), "boat-1", &layout(&home)).unwrap();
    let (code, output) = tokio::task::spawn_blocking({
        let (script, home) = (script.to_string(), home.clone());
        move || run(&script, &home)
    })
    .await
    .unwrap();
    assert_eq!(code, exit::OPENCODE_VERSION, "{output}");
    assert!(!home.join("ftll-data/joined").exists());

    // A tampered release: refused before anything is installed or run.
    for (ftll_path, oc_path, want) in [
        ("/evil.tar.gz", "/oc.tgz", exit::FTLL_HASH),
        ("/ftll.tar.gz", "/oc-evil.tgz", exit::OPENCODE_HASH),
        ("/missing.tar.gz", "/oc.tgz", exit::DOWNLOAD),
    ] {
        let home = dir.path().join(format!("bad{want}"));
        std::fs::create_dir_all(&home).unwrap();
        let script = bootstrap::script(
            &pins(ftll_path, oc_path),
            &PairingLink::new(LINK),
            "boat-1",
            &layout(&home),
        )
        .unwrap();
        let (code, output) = tokio::task::spawn_blocking({
            let (script, home) = (script.to_string(), home.clone());
            move || run(&script, &home)
        })
        .await
        .unwrap();
        assert_eq!(code, want, "{output}");
        assert!(
            !home.join("ftll-data/joined").exists(),
            "joined despite exit {want}"
        );
        assert!(!home.join("ftll-data/pwned").exists(), "the tampered binary ran");
        if want != exit::OPENCODE_HASH {
            assert!(!home.join("bin/ftll").exists(), "installed despite exit {want}");
        }
    }
}

/// With U7's real verification: a signed release installs; a release tampered after signing is
/// refused by the VM, and an unsigned one by the commander before anything is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_commander_pins_only_a_signed_release() {
    use ftll_provision::drive::Pinner;
    use ftll_provision::pin::{ReleasePinner, TARGET};
    use ftll_release::fake::FakeGithub;
    use ftll_release::sign::Keys;

    let dir = tempfile::tempdir().unwrap();
    let asset = ftll_release::binary_asset_for(TARGET);
    let ftll = tarball(dir.path(), "ftll", &[("ftll", FAKE_FTLL)]);
    let opencode = tarball(dir.path(), "oc", &[("package/bin/opencode", FAKE_OPENCODE)]);
    let base = serve(vec![("/oc.tgz", opencode.clone())]).await;

    let keys = Keys::generate();
    let github = FakeGithub::start().await;
    github.publish(&keys, "v9.9.9", "", vec![(asset.clone(), ftll)]);
    github.publish_raw("v9.9.8", "", vec![(asset.clone(), b"unsigned".to_vec())]);
    let pinner = |tag: &str| ReleasePinner {
        source: ftll_release::Source::with_key(&github.api(), &keys.public()),
        tag: tag.into(),
        opencode_version: "2.4.6".into(),
        opencode: Artifact {
            url: format!("{base}/oc.tgz"),
            check: Check::Sha512Integrity(format!(
                "sha512-{}",
                base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&opencode))
            )),
        },
        allow_http: true,
    };

    let refused = pinner("v9.9.8").pins().await.unwrap_err();
    assert!(refused.contains("isn't signed"), "{refused}");
    let mut strict = pinner("v9.9.9");
    strict.allow_http = false;
    assert!(strict.pins().await.unwrap_err().contains("HTTPS"));

    let layout = |home: &Path| Layout {
        user: "nobody".into(),
        data_dir: home.join("ftll-data").to_str().unwrap().into(),
        bin_dir: home.join("bin").to_str().unwrap().into(),
        service: false,
    };
    let pins = pinner("v9.9.9").pins().await.unwrap();
    for (name, tamper) in [("signed", false), ("tampered", true)] {
        if tamper {
            github.tamper(
                "v9.9.9",
                &asset,
                tarball(dir.path(), "evil2", &[("ftll", "#!/bin/sh\nexit 0\n")]),
            );
        }
        let home = dir.path().join(name);
        std::fs::create_dir_all(&home).unwrap();
        let script = bootstrap::script(&pins, &PairingLink::new(LINK), "boat-1", &layout(&home)).unwrap();
        let (code, output) = tokio::task::spawn_blocking({
            let (script, home) = (script.to_string(), home.clone());
            move || run(&script, &home)
        })
        .await
        .unwrap();
        let want = if tamper { exit::FTLL_HASH } else { 0 };
        assert_eq!(code, want, "{name}: {output}");
        assert_eq!(home.join("bin/ftll").exists(), !tamper, "{name}");
    }
}
