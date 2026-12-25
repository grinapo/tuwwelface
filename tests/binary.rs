//! Runs the real program.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tuwwelface"));
    command.env_remove("RUST_LOG").env("NO_COLOR", "1");
    command
}

fn run(args: &[&str]) -> Output {
    program().args(args).output().unwrap()
}

/// Writes a configuration that listens on a free port.
fn write_config(name: &str, asset_dir: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let text = format!(
        r#"
        listen = "127.0.0.1:0"
        public_url = "https://admin.example.org"
        [homeserver]
        url = "http://127.0.0.1:1"
        public_url = "https://matrix.example.org"
        [ui]
        asset_dir = "{asset_dir}"
        "#
    );
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn version_and_help_succeed() {
    let version = run(&["--version"]);
    assert!(version.status.success());
    assert!(version.stdout.starts_with(b"tuwwelface 0."));
    assert!(run(&["--help"]).status.success());
}

#[test]
fn wrong_arguments_are_refused() {
    for args in [
        &[][..],
        &["--config"],
        &["--unknown"],
        &["--version", "extra"],
        &["--config", "file", "--devtest"],
        &["--config", "file", "--other"],
        &["--config", "file", "--devtest", "log", "extra"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stderr.starts_with(b"error: "));
    }
}

#[test]
fn startup_errors_name_the_cause() {
    let output = run(&["--config", "/nonexistent/file.toml"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("/nonexistent/file.toml"));

    let config = write_config("no-assets.toml", "/nonexistent/assets");
    let output = run(&["--config", config.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("/nonexistent/assets"));
}

#[test]
fn the_program_starts_with_the_shipped_assets() {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let config = write_config("valid.toml", assets);
    let mut child = program()
        .arg("--config")
        .arg(config)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let started = lines
        .map_while(Result::ok)
        .any(|line| line.contains("started"));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(started);
}

#[test]
fn the_program_stops_when_told_to() {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let config = write_config("stops.toml", assets);
    let mut child = program()
        .arg("--config")
        .arg(config)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(
        lines
            .by_ref()
            .map_while(Result::ok)
            .any(|line| line.contains("started"))
    );
    let kill = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(kill.success());
    let stopped = lines
        .map_while(Result::ok)
        .any(|line| line.ends_with("stopped"));
    assert!(child.wait().unwrap().success());
    assert!(stopped);
}

#[test]
fn an_unusable_log_level_is_reported() {
    let output = program()
        .env("RUST_LOG", "tuwwelface=debgu")
        .args(["--config", "/nonexistent/file.toml"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(log.contains("RUST_LOG cannot be used"), "{log}");
}

#[test]
fn an_unwritable_measurement_file_stops_the_start() {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let config = write_config("devtest.toml", assets);
    let config = config.to_str().unwrap();
    let output = run(&["--config", config, "--devtest", "/nonexistent/dir/log"]);
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(
        log.contains("cannot write measurements to /nonexistent/dir/log"),
        "{log}"
    );
}
