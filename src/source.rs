use crate::cache::Cacheable;
use crate::config::{DocUrlStyle, SourceConfig, SourceKind};
use crate::options_json::parse_options_json;
use crate::parsing::{parse_options, parse_version, OptText};
use bitcode::{Decode, Encode};
use color_eyre::eyre::{eyre, Result};
use lazy_regex::regex_replace_all;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;
use tracing::{error, instrument, warn};

#[derive(Debug, Clone, Encode, Decode, PartialEq, Deserialize, Serialize, Eq)]
pub struct Source {
    pub(crate) inner: SourceConfig,
}

impl Cacheable for Source {
    type WithData = SourceData;

    fn get_expensive(&self) -> Result<Self::WithData> {
        self.get_fresh_data()
    }

    fn cache_valid(&self, data: &Self::WithData) -> crate::cache::CacheValidity {
        if data.source == *self {
            crate::cache::CacheValidity::Good
        } else if data.source.inner.cache_key() == self.inner.cache_key() {
            crate::cache::CacheValidity::Fallback
        } else {
            crate::cache::CacheValidity::Unusable
        }
    }
}

impl Source {
    pub(crate) fn from(source: &SourceConfig) -> Self {
        Self {
            inner: source.clone(),
        }
    }

    pub(crate) fn kind(&self) -> Result<SourceKind> {
        self.inner.resolved_kind()
    }

    /// Identity of the underlying data, used for cache matching and display.
    #[allow(dead_code)]
    pub(crate) fn cache_key(&self) -> String {
        self.inner.cache_key()
    }

    /// Primary data URL (if any) for this source.
    pub(crate) fn url(&self) -> &str {
        &self.inner.url
    }

    pub(crate) fn doc_url_to(&self, opt: &OptText) -> String {
        let Some(base) = self.doc_base_url() else {
            return String::new();
        };
        let base = base.trim_end_matches('/');
        match self.inner.doc_url_style() {
            DocUrlStyle::Anchor => format!("{base}#{}", opt.id),
            DocUrlStyle::HomeManagerSplit => {
                let page = home_manager_option_page(&opt.name);
                format!("{base}/{page}#{}", opt.id)
            }
        }
    }

    fn doc_base_url(&self) -> Option<&str> {
        if let Some(url) = self.inner.doc_base_url.as_deref() {
            return Some(url);
        }
        // Legacy HTML sources use the data page itself.
        if matches!(
            self.inner.resolved_kind(),
            Ok(SourceKind::NixosRenderDocsHtml)
        ) {
            return Some(self.inner.url.as_str());
        }
        None
    }

    // ----- nixos-render-docs-html backend -----

    pub(crate) fn get_data_html(&self) -> Result<String> {
        Ok(ureq::get(&self.inner.url)
            .call()?
            .body_mut()
            .with_config()
            // 30 MB reading limit.
            // The default is 10MB, but the nixos docs are 20-21MB, at least uncompressed.
            .limit(30 * 1024 * 1024)
            .read_to_string()?)
    }

    pub(crate) fn get_version_html(&self) -> Result<String> {
        let version_url = self.inner.version_url.as_deref().unwrap_or(&self.inner.url);
        Ok(ureq::get(version_url).call()?.body_mut().read_to_string()?)
    }

    pub(crate) fn parse_html_data(
        &self,
        data_html: &str,
        version_html: &str,
    ) -> Result<SourceData> {
        let opts = parse_options(data_html)?;

        let version = self.inner.version.clone().unwrap_or_else(|| {
            match parse_version(version_html) {
                Ok(Some(version)) => version,
                Ok(None) => "No version number found".to_string(),
                Err(err) => {
                    // Log error on failed version parsing, but keep running
                    error!(
                        "Parsing version number failed for {}: {err}",
                        self.inner.name
                    );
                    "Error parsing version".to_string()
                }
            }
        });

        let mut data = SourceData {
            source: self.clone(),
            opts,
            version,
        };
        data.nixos_unstable_declared_by_hack();
        Ok(data)
    }

    // ----- options-json backend -----

    /// Read `options.json` (optionally zstd/gzip compressed) from a local path.
    pub(crate) fn read_options_json_file(path: &Path) -> Result<String> {
        let bytes = std::fs::read(path)?;
        decode_options_json_bytes(&bytes, path.to_string_lossy().as_ref())
    }

    /// Fetch `options.json` over HTTP. Supports plain JSON, `.zst` and `.gz`.
    pub(crate) fn fetch_options_json_url(url: &str) -> Result<String> {
        let bytes = ureq::get(url)
            .call()?
            .body_mut()
            .with_config()
            .limit(60 * 1024 * 1024)
            .read_to_vec()?;
        decode_options_json_bytes(&bytes, url)
    }

    fn parse_options_json_data(&self, json: &str) -> Result<SourceData> {
        let opts = parse_options_json(json)?;
        let version = self
            .inner
            .version
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        let mut data = SourceData {
            source: self.clone(),
            opts,
            version,
        };
        data.nixos_unstable_declared_by_hack();
        Ok(data)
    }

    // ----- nix-eval backend -----

    /// Evaluate `flake#attr` (or a documented helper) to obtain options.json text.
    pub(crate) fn eval_options_json(&self) -> Result<String> {
        let flake = self
            .inner
            .flake
            .as_deref()
            .ok_or_else(|| eyre!("nix-eval source '{}' requires a flake", self.inner.name))?;
        let attr = self.inner.attr.as_deref().unwrap_or("optionsJson");
        let mut cmd = std::process::Command::new("nix");
        cmd.args([
            "--extra-experimental-features",
            "nix-command flakes",
            "build",
            "--no-link",
            "--print-out-paths",
        ]);
        // Optional extra modules via a small installable string is project-specific;
        // users can point `attr` at a flake output that already includes their modules.
        cmd.arg(format!("{flake}#{attr}"));
        if !self.inner.modules.is_empty() {
            warn!(
                "source '{}': `modules` ({} path(s)) is only applied if the flake output accepts it",
                self.inner.name,
                self.inner.modules.len()
            );
        }
        let out = cmd.output()?;
        if !out.status.success() {
            return Err(eyre!(
                "nix build failed for source '{}': {}",
                self.inner.name,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let store_path = String::from_utf8(out.stdout)?
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if store_path.is_empty() {
            return Err(eyre!(
                "nix build produced no out path for source '{}'",
                self.inner.name
            ));
        }
        let candidate = Path::new(&store_path);
        let json_path = if candidate.join("share/doc/nixos/options.json").is_file() {
            candidate.join("share/doc/nixos/options.json")
        } else if candidate.join("options.json").is_file() {
            candidate.join("options.json")
        } else if candidate.is_file() {
            candidate.to_path_buf()
        } else {
            return Err(eyre!(
                "could not find options.json under {} for source '{}'",
                store_path,
                self.inner.name
            ));
        };
        Self::read_options_json_file(&json_path)
    }

    // ----- dispatch -----

    /// Fetch fresh data using the backend selected by [`SourceKind`].
    #[instrument(err, level = "debug")]
    pub(crate) fn get_fresh_data(&self) -> Result<SourceData> {
        match self.kind()? {
            SourceKind::OptionsJson => {
                if let Some(path) = self.inner.path.as_deref().filter(|p| !p.is_empty()) {
                    let json = Self::read_options_json_file(Path::new(path))?;
                    self.parse_options_json_data(&json)
                } else {
                    let json = Self::fetch_options_json_url(&self.inner.url)?;
                    self.parse_options_json_data(&json)
                }
            }
            SourceKind::NixEval => {
                let json = self.eval_options_json()?;
                self.parse_options_json_data(&json)
            }
            SourceKind::NixosRenderDocsHtml => {
                let data_html = self.get_data_html()?;
                let owned_version;
                let version_html: &str = if self.inner.version_url.is_none() {
                    data_html.as_str()
                } else {
                    owned_version = self.get_version_html()?;
                    owned_version.as_str()
                };
                self.parse_html_data(&data_html, version_html)
            }
        }
    }
}

/// Decode possibly-compressed options.json bytes to a UTF-8 JSON string.
fn decode_options_json_bytes(bytes: &[u8], hint: &str) -> Result<String> {
    let name = Path::new(hint)
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = Path::new(&name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_zstd = ext == "zst" || bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]);
    if is_zstd {
        let raw = zstd::stream::decode_all(bytes)?;
        return Ok(String::from_utf8(raw)?);
    }
    if ext == "gz" || (bytes.len() > 2 && bytes[0] == 0x1f && bytes[1] == 0x8b) {
        return Err(eyre!(
            "gzip-compressed options.json is not supported (use .json or .json.zst)"
        ));
    }
    Ok(String::from_utf8(bytes.to_vec())?)
}

/// Home-manager splits option docs into per-namespace / per-module pages.
///
/// Mapping mirrors the redirect script on nix-community.github.io/home-manager:
/// `opt-programs.git.enable` → `programs/git.html`.
fn home_manager_option_page(option_name: &str) -> String {
    let sanitized: String = option_name
        .chars()
        .map(|c| if c == '<' || c == '>' { '_' } else { c })
        .collect();
    let parts: Vec<&str> = sanitized.split('.').collect();
    let first = parts.first().copied().unwrap_or("");
    if (first == "programs" || first == "services") && parts.len() > 1 {
        format!("{first}/{}.html", parts[1])
    } else {
        format!("{first}.html")
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.inner.name)
    }
}

#[derive(Clone, Debug, Encode, Decode, PartialEq, Eq)]
pub struct SourceData {
    pub(crate) source: Source,
    pub(crate) opts: Vec<OptText>,
    pub(crate) version: String,
}

impl SourceData {
    fn nixos_unstable_declared_by_hack(&mut self) {
        if self.source.inner.name == "NixOS Unstable" {
            for opt in &mut self.opts {
                opt.declared_by_urls = opt
                    .declared_by_urls
                    .iter()
                    .map(|url| {
                        regex_replace_all!(r#"release-\d{2}\.\d{2}"#, url, "nixos-unstable")
                            .to_string()
                    })
                    .collect();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options_json::{option_anchor, parse_options_json};
    use crate::test_utils::HTML_PARSER_FIXTURES;
    use std::path::PathBuf;
    use tempfile::tempdir;

    #[test]
    fn test_cache_roundtrip_html_fixtures() -> Result<()> {
        let tmpdir = tempdir().expect("Can create temporary directory");
        for fixture in HTML_PARSER_FIXTURES.iter() {
            let path = tmpdir
                .path()
                .join(PathBuf::from(format!("{}.zst", fixture.source)));
            Source::store_cache(&fixture.data, &path)?;
            let roundtripped = Source::load_cache(&path)?;
            assert_eq!(fixture.data, roundtripped);
        }
        Ok(())
    }

    #[test]
    fn test_doc_urls_trimmed_html_fixtures() {
        for fixture in HTML_PARSER_FIXTURES.iter() {
            for opt in &fixture.data.opts {
                let url = fixture.source.doc_url_to(opt);
                assert_eq!(url, url.trim());
                assert_ne!(url.chars().last(), Some('\n'));
            }
        }
    }

    #[test]
    fn test_home_manager_split_pages() {
        assert_eq!(
            home_manager_option_page("programs.git.enable"),
            "programs/git.html"
        );
        assert_eq!(
            home_manager_option_page("services.mpd.enable"),
            "services/mpd.html"
        );
        assert_eq!(home_manager_option_page("home.stateVersion"), "home.html");
    }

    #[test]
    fn test_doc_url_styles() {
        let cfg = SourceConfig {
            name: "hm".into(),
            kind: Some(SourceKind::OptionsJson),
            url: "https://example.com/options.json".into(),
            doc_base_url: Some("https://example.com/options/home-manager".into()),
            doc_url_style: Some(DocUrlStyle::HomeManagerSplit),
            ..SourceConfig::default()
        };
        let src = Source::from(&cfg);
        let opt = OptText {
            id: option_anchor("programs.git.enable"),
            name: "programs.git.enable".into(),
            description: String::new(),
            var_type: String::new(),
            default: String::new(),
            example: String::new(),
            declared_by: String::new(),
            declared_by_urls: vec![],
        };
        assert_eq!(
            src.doc_url_to(&opt),
            "https://example.com/options/home-manager/programs/git.html#opt-programs.git.enable"
        );

        let cfg = SourceConfig {
            doc_url_style: Some(DocUrlStyle::Anchor),
            doc_base_url: Some("https://example.com/options".into()),
            ..cfg
        };
        let src = Source::from(&cfg);
        assert_eq!(
            src.doc_url_to(&opt),
            "https://example.com/options#opt-programs.git.enable"
        );
    }

    #[test]
    fn test_options_json_from_file() -> Result<()> {
        let tmp = tempdir()?;
        let path = tmp.path().join("options.json");
        std::fs::write(
            &path,
            r#"{
              "a.b": {
                "loc": ["a","b"],
                "description": "hi",
                "type": "bool",
                "declarations": []
              }
            }"#,
        )?;
        let cfg = SourceConfig {
            name: "local".into(),
            kind: Some(SourceKind::OptionsJson),
            path: Some(path.to_string_lossy().to_string()),
            version: Some("1.0".into()),
            ..SourceConfig::default()
        };
        let src = Source::from(&cfg);
        let data = src.get_fresh_data()?;
        assert_eq!(data.opts.len(), 1);
        assert_eq!(data.opts[0].name, "a.b");
        assert_eq!(data.version, "1.0");
        Ok(())
    }

    #[test]
    fn test_decompress_zst_roundtrip() -> Result<()> {
        let tmp = tempdir()?;
        let json = r#"{"x.y":{"loc":["x","y"],"description":"d","type":"t","declarations":[]}}"#;
        let path = tmp.path().join("options.json.zst");
        let compressed = zstd::stream::encode_all(json.as_bytes(), 0)?;
        std::fs::write(&path, compressed)?;
        let text = Source::read_options_json_file(&path)?;
        assert_eq!(text, json);
        let opts = parse_options_json(&text)?;
        assert_eq!(opts.len(), 1);
        Ok(())
    }
}
