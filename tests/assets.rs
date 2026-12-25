//! Loading and serving the asset directory, and checks of the shipped files.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use common::{client, config, shipped_assets, start};
use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, CONTENT_TYPE};
use tuwwelface::web::{App, router};

/// A small valid asset directory that is removed at the end of the test.
struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("assets-{}-{number}", std::process::id());
        let dir = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
        for file in [
            "layout.css",
            "fonts.css",
            "htmx.min.js",
            "icons/app.svg",
            "icons/no-preview.svg",
            "icons/refresh.svg",
            "icons/theme.svg",
            "themes/dark.css",
        ] {
            dir.write(file, "/* test */");
        }
        dir
    }

    fn write(&self, name: &str, content: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn load(&self) -> Result<String, String> {
        match App::new(config(&self.0, "")) {
            Ok(app) => Ok(app.assets.base()),
            Err(error) => Err(format!("{error:#}")),
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn missing_files_are_named() {
    for file in ["layout.css", "themes/dark.css", "icons/theme.svg"] {
        let dir = TestDir::new();
        dir.load().unwrap();
        fs::remove_file(dir.0.join(file)).unwrap();
        assert!(dir.load().unwrap_err().contains(file));
    }
    let missing = config(Path::new("/nonexistent/assets"), "");
    assert!(App::new(missing).is_err());
}

#[test]
fn links_out_of_the_directory_are_refused() {
    let dir = TestDir::new();
    symlink("layout.css", dir.0.join("inside.css")).unwrap();
    dir.load().unwrap();
    symlink("/etc/passwd", dir.0.join("passwd.txt")).unwrap();
    assert!(dir.load().unwrap_err().contains("passwd.txt leads out"));
}

#[test]
fn directory_loops_are_refused() {
    let dir = TestDir::new();
    symlink(".", dir.0.join("loop")).unwrap();
    assert!(dir.load().unwrap_err().contains("link to a directory"));
}

#[test]
fn unlisted_font_hosts_are_refused() {
    let dir = TestDir::new();
    dir.write("fonts.css", "src: url(https://fonts.example/a.woff2)");
    assert!(dir.load().unwrap_err().contains("https://fonts.example"));
    let listed = config(&dir.0, "font_hosts = [\"https://fonts.example\"]");
    assert!(App::new(listed).is_ok());
}

#[test]
fn addresses_change_with_the_content() {
    let dir = TestDir::new();
    let before = dir.load().unwrap();
    assert_eq!(before, dir.load().unwrap());
    dir.write("themes/dark.css", "/* changed */");
    assert_ne!(before, dir.load().unwrap());
}

#[tokio::test]
async fn files_are_served_with_type_and_cache_rules() {
    let app = App::new(config(shipped_assets(), "")).unwrap();
    let current = app.assets.base();
    let base = start(router, config(shipped_assets(), "")).await;
    let http = client();
    for (path, content_type) in [
        ("layout.css", "text/css; charset=utf-8"),
        ("icons/app.svg", "image/svg+xml"),
        ("fonts/Marmelad-Regular.ttf", "font/ttf"),
        ("fonts/OFL.txt", "text/plain; charset=utf-8"),
    ] {
        let response = http
            .get(format!("{base}{current}/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], content_type);
        assert!(
            response.headers()[CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
        let body = response.bytes().await.unwrap();
        assert_eq!(body, fs::read(shipped_assets().join(path)).unwrap());
    }
    let old = http
        .get(format!("{base}/assets/old/layout.css"))
        .send()
        .await
        .unwrap();
    assert_eq!(old.status(), StatusCode::OK);
    assert_eq!(old.headers()[CACHE_CONTROL], "no-cache");
}

#[tokio::test]
async fn paths_cannot_leave_the_directory() {
    let base = start(router, config(shipped_assets(), "")).await;
    for path in [
        "%2e%2e/Cargo.toml",
        "..%2fCargo.toml",
        "fonts/..%2f..%2fCargo.toml",
        "%2fetc%2fpasswd",
        "layout.css%00",
        "",
    ] {
        let response = client()
            .get(format!("{base}/assets/x/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path:?}");
    }
}

/// The variables that a theme sets.
fn variables(theme: &str) -> BTreeMap<String, String> {
    let css = fs::read_to_string(shipped_assets().join("themes").join(theme)).unwrap();
    css.lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("--")?
                .strip_suffix(';')?
                .split_once(": ")
        })
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Relative luminance as defined by WCAG 2.
fn luminance(colour: &str) -> f64 {
    let value = u32::from_str_radix(colour.strip_prefix('#').unwrap(), 16).unwrap();
    let channel = |shift: u32| {
        let c = f64::from((value >> shift) & 0xff) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

#[test]
fn shipped_themes_are_complete_and_readable() {
    let dark = variables("dark.css");
    let light = variables("light.css");
    assert!(dark.keys().eq(light.keys()));
    for theme in [&dark, &light] {
        for (text, background) in [
            ("text", "page"),
            ("text", "surface"),
            ("text", "selected"),
            ("muted", "page"),
            ("muted", "surface"),
            ("link", "page"),
            ("link", "surface"),
            ("accent", "page"),
            ("accent", "surface"),
            ("problem", "surface"),
            ("button-text", "button"),
        ] {
            let (a, b) = (luminance(&theme[text]), luminance(&theme[background]));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.5, "{text} on {background}: {contrast:.2}");
        }
    }
}
