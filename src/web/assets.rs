//! Loads, checks and serves the asset directory.
//!
//! All files are read at startup and requests are answered from memory, so a
//! request path is never used to open a file. One hash covers the whole
//! directory and is part of every asset address: a changed file changes all
//! addresses, and relative references between assets keep working.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use tracing::{info, warn};

use super::App;
use super::error::WebError;
use super::page::PageContext;
use crate::config::{Origin, ThemeName, Ui};

/// Files without which pages would be unusable.
const REQUIRED: [&str; 7] = [
    "layout.css",
    "fonts.css",
    "htmx.min.js",
    "icons/app.svg",
    "icons/no-preview.svg",
    "icons/refresh.svg",
    "icons/theme.svg",
];
/// Limit for all files together, as they are kept in memory.
const MAX_TOTAL: u64 = 64 * 1024 * 1024;

/// The content of the asset directory.
pub struct Assets {
    version: String,
    files: BTreeMap<String, Asset>,
    themes: Vec<ThemeName>,
}

struct Asset {
    content_type: &'static str,
    body: Bytes,
}

impl Assets {
    /// Reads the asset directory named in the configuration.
    ///
    /// Fails if a required file is missing, a link leads out of the directory,
    /// or `fonts.css` uses a host that is not configured.
    pub fn load(ui: &Ui) -> Result<Self> {
        let dir = &ui.asset_dir;
        let root = dir
            .canonicalize()
            .with_context(|| format!("cannot open asset directory {}", dir.display()))?;
        let mut files = BTreeMap::new();
        let mut budget = MAX_TOTAL;
        read_dir(&root, &root, "", &mut budget, &mut files)?;

        let default_theme = format!("themes/{}.css", ui.theme);
        for name in REQUIRED.into_iter().chain([default_theme.as_str()]) {
            ensure!(
                files.contains_key(name),
                "required file {name} is missing from asset directory {}",
                dir.display()
            );
        }
        if let Some(fonts) = files.get("fonts.css") {
            check_font_hosts(&fonts.body, &ui.font_hosts)?;
        }

        let themes = files.keys().filter_map(|name| theme_of(name)).collect();
        let mut hasher = DefaultHasher::new();
        for (name, asset) in &files {
            (name, asset.body.as_ref()).hash(&mut hasher);
        }
        let assets = Self {
            version: format!("{:016x}", hasher.finish()),
            files,
            themes,
        };
        info!(
            directory = %dir.display(),
            files = assets.files.len(),
            themes = assets.themes.len(),
            version = assets.version,
            "assets loaded"
        );
        Ok(assets)
    }

    /// Prefix of all asset addresses, without a trailing slash.
    pub fn base(&self) -> String {
        format!("/assets/{}", self.version)
    }

    /// Address of the icon shown in place of a picture.
    pub fn no_preview(&self) -> String {
        format!("{}/icons/no-preview.svg", self.base())
    }

    /// The available theme with this name.
    pub fn theme(&self, name: &str) -> Option<&ThemeName> {
        self.themes.iter().find(|theme| theme.as_str() == name)
    }

    /// The theme that follows `current` when switching through all of them.
    pub fn theme_after<'a>(&'a self, current: &'a ThemeName) -> &'a ThemeName {
        self.themes
            .iter()
            .skip_while(|theme| *theme != current)
            .nth(1)
            .or(self.themes.first())
            .unwrap_or(current)
    }
}

fn theme_of(name: &str) -> Option<ThemeName> {
    let stem = name.strip_prefix("themes/")?.strip_suffix(".css")?;
    match ThemeName::try_from(stem.to_owned()) {
        Ok(theme) => Some(theme),
        Err(error) => {
            warn!("theme ignored: {error:#}");
            None
        }
    }
}

fn read_dir(
    root: &Path,
    dir: &Path,
    prefix: &str,
    budget: &mut u64,
    files: &mut BTreeMap<String, Asset>,
) -> Result<()> {
    let entries = fs::read_dir(dir).with_context(|| format!("cannot list {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot list {}", dir.display()))?;
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            warn!(path = %path.display(), "asset ignored: its name is not UTF-8");
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let name = format!("{prefix}{file_name}");
        let real = path
            .canonicalize()
            .with_context(|| format!("cannot open {}", path.display()))?;
        ensure!(
            real.starts_with(root),
            "{} leads out of the asset directory",
            path.display()
        );
        let info =
            fs::metadata(&real).with_context(|| format!("cannot open {}", path.display()))?;
        if info.is_dir() {
            // A linked directory could contain itself.
            ensure!(
                entry.file_type()?.is_dir(),
                "{} is a link to a directory, which is not supported",
                path.display()
            );
            read_dir(root, &path, &format!("{name}/"), budget, files)?;
        } else if let Some(content_type) = content_type(&name).filter(|_| info.is_file()) {
            *budget = budget
                .checked_sub(info.len())
                .with_context(|| format!("asset directory is larger than {MAX_TOTAL} bytes"))?;
            let body =
                fs::read(&real).with_context(|| format!("cannot read {}", path.display()))?;
            files.insert(
                name,
                Asset {
                    content_type,
                    body: body.into(),
                },
            );
        } else {
            warn!(path = %path.display(), "asset ignored: unknown file type");
        }
    }
    Ok(())
}

fn content_type(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return None,
    })
}

/// Reports external font addresses that browsers would silently block.
fn check_font_hosts(css: &[u8], allowed: &[Origin]) -> Result<()> {
    let css = std::str::from_utf8(css).context("fonts.css is not UTF-8")?;
    for part in css.split("url(").skip(1) {
        let address = part.split(')').next().unwrap_or_default();
        let address = address.trim().trim_matches(['"', '\'']);
        if !address.contains("//") {
            continue;
        }
        let end = address
            .match_indices('/')
            .nth(2)
            .map_or(address.len(), |(index, _)| index);
        let Ok(host) = Origin::try_from(address[..end].to_owned()) else {
            bail!("fonts.css contains an invalid address: {address:?}");
        };
        ensure!(
            allowed.contains(&host),
            "fonts.css uses {host}, which is not listed in ui.font_hosts"
        );
    }
    Ok(())
}

/// Answers requests for asset files.
pub(super) async fn serve(
    State(app): State<Arc<App>>,
    UrlPath((version, path)): UrlPath<(String, String)>,
    context: PageContext,
) -> Response {
    let Some(asset) = app.assets.files.get(&path) else {
        return WebError::NotFound.into_page(&context);
    };
    // A page from before a restart may ask for an old version. It gets the
    // current file, but must not remember it under the old address.
    let cache = if version == app.assets.version {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = [(CONTENT_TYPE, asset.content_type), (CACHE_CONTROL, cache)];
    (headers, asset.body.clone()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(css: &str, allowed: &[&str]) -> Result<()> {
        let allowed: Vec<_> = allowed
            .iter()
            .map(|host| Origin::try_from((*host).to_owned()).unwrap())
            .collect();
        check_font_hosts(css.as_bytes(), &allowed)
    }

    #[test]
    fn local_fonts_need_no_host() {
        check("/* https://a.example */ src: url(fonts/a.ttf)", &[]).unwrap();
    }

    #[test]
    fn external_fonts_need_a_listed_host() {
        let css = "src: url( \"https://fonts.example/s/a.woff2\" )";
        check(css, &["https://fonts.example"]).unwrap();
        let error = check(css, &["https://other.example"]).unwrap_err();
        assert!(error.to_string().contains("https://fonts.example"));
        check("src: url(//fonts.example/a)", &["https://fonts.example"]).unwrap_err();
        check(
            "src: url(https://fonts.example.evil/a)",
            &["https://fonts.example"],
        )
        .unwrap_err();
    }

    #[test]
    fn unusual_theme_file_names_are_ignored() {
        assert!(theme_of("themes/dark.css").is_some());
        assert!(theme_of("themes/My Theme.css").is_none());
        assert!(theme_of("themes/sub/dark.css").is_none());
        assert!(theme_of("layout.css").is_none());
    }
}
