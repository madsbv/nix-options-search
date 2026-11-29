use bitcode::{Decode, Encode};
use color_eyre::eyre::Result;
use figment::{
    providers::{Env, Format, Serialized, Toml},
    Figment,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{
    consts::BUILTIN_SOURCES,
    project_paths::{self, project_env_name},
};

#[derive(PartialEq, Debug, Deserialize, Serialize, Eq)]
pub struct UserConfig {
    /// Order matters
    pub(super) sources: Vec<SourceConfig>,
    pub(super) use_cache: bool,
    pub(super) auto_refresh_cache: bool,
    #[serde(with = "humantime_serde")]
    pub(super) cache_duration: std::time::Duration,
    pub(super) cache_dir: PathBuf,
    pub(super) enable_logging: bool,
    /// The directives syntax: <https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html#example-syntax>
    pub(super) log_level: String,
    pub(super) log_file: PathBuf,
}

/// How a source's documentation is obtained and parsed.
///
/// The legacy HTML format is specifically the `DocBook` XHTML produced by
/// `nixos-render-docs` (`dl.variablelist` with paired `dt`/`dd` and
/// `<span class="emphasis"><em>Type:</em></span>`-style field separators).
#[derive(Debug, Clone, Copy, Encode, Decode, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    /// Nix module `options.json` (see the `nox-docs` `options-json-v1` contract).
    #[default]
    OptionsJson,
    /// Evaluate a flake/attr with `Nix` to produce an `options.json`, then parse it.
    NixEval,
    /// `DocBook` XHTML from `nixos-render-docs`.
    NixosRenderDocsHtml,
}

/// How to build documentation URLs (`<enter>` in the TUI) for options in a source.
#[derive(Debug, Clone, Copy, Encode, Decode, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DocUrlStyle {
    /// `{doc_base_url}#opt-{sanitized-name}` (NixOS, nix-darwin).
    #[default]
    Anchor,
    /// Home-manager split pages:
    /// `{doc_base_url}/{namespace}/{module}.html#opt-{sanitized-name}`
    HomeManagerSplit,
}

// Source specification loaded from user config.
// Combine with global cache config to get an actual source.
#[derive(Debug, Clone, Default, Encode, Decode, PartialEq, Deserialize, Serialize, Eq)]
pub struct SourceConfig {
    /// The name/title of the source
    pub(crate) name: String,

    /// How to fetch/parse this source. If omitted, inferred from the other fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<SourceKind>,

    /// Remote document: `options.json` (optionally `.zst`/`.gz`) or a
    /// `nixos-render-docs` HTML page.
    #[serde(default)]
    pub(crate) url: String,

    /// Local path to an `options.json` file (`kind = "options-json"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,

    /// Flake ref to evaluate (`kind = "nix-eval"`), e.g. `github:nix-community/home-manager`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) flake: Option<String>,

    /// Attribute producing `options.json` for `nix-eval`
    /// (defaults to `packages.<system>.docs-json`-style helper docs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) attr: Option<String>,

    /// Extra module files to include when evaluating (`kind = "nix-eval"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) modules: Vec<String>,

    /// Base documentation URL used to open options in a browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) doc_base_url: Option<String>,

    /// How `doc_base_url` maps to per-option pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) doc_url_style: Option<DocUrlStyle>,

    /// An optional url from which to try to parse the version number for the source, if it's not found on the main data page
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) version_url: Option<String>,

    /// Static version label, used instead of scraping a version page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<String>,
}

impl SourceConfig {
    /// Resolve the effective [`SourceKind`], inferring from fields when `kind` is unset.
    ///
    /// Inference rules (used for backward compatibility with configs that only
    /// set `url`):
    /// - `path` set → `options-json`
    /// - `flake` set → `nix-eval`
    /// - `url` looks like JSON → `options-json`
    /// - otherwise `url` → `nixos-render-docs-html`
    pub(crate) fn resolved_kind(&self) -> Result<SourceKind> {
        if let Some(kind) = self.kind {
            return Ok(kind);
        }
        if self.path.is_some() {
            return Ok(SourceKind::OptionsJson);
        }
        if self.flake.is_some() {
            return Ok(SourceKind::NixEval);
        }
        if self.url_looks_like_options_json() {
            return Ok(SourceKind::OptionsJson);
        }
        if !self.url.is_empty() {
            return Ok(SourceKind::NixosRenderDocsHtml);
        }
        Err(color_eyre::eyre::eyre!(
            "source '{}': set kind, path, flake, or url",
            self.name
        ))
    }

    fn url_looks_like_options_json(&self) -> bool {
        let path = self.url.split(['?', '#']).next().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or("");
        let lower = name.to_ascii_lowercase();
        let ext = std::path::Path::new(name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        lower == "options.json" || ext == "json" || ext == "zst" || ext == "gz"
    }

    /// Stable identity used to match cache entries to sources.
    pub(crate) fn cache_key(&self) -> String {
        match self.resolved_kind() {
            Ok(SourceKind::NixEval) => {
                let attr = self.attr.as_deref().unwrap_or("");
                let modules = self.modules.join(",");
                format!(
                    "nix-eval:{}:{}:{}",
                    self.flake.as_deref().unwrap_or(""),
                    attr,
                    modules
                )
            }
            Ok(SourceKind::OptionsJson) => {
                self.path.as_deref().filter(|p| !p.is_empty()).map_or_else(
                    || format!("url:{}", self.url),
                    |path| format!("path:{path}"),
                )
            }
            Ok(SourceKind::NixosRenderDocsHtml) | Err(_) => format!("url:{}", self.url),
        }
    }

    /// Whether this source can produce a documentation URL for an option.
    pub(crate) fn doc_url_style(&self) -> DocUrlStyle {
        self.doc_url_style.unwrap_or_default()
    }
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            sources: BUILTIN_SOURCES.into_iter().cloned().collect(),
            use_cache: true,
            auto_refresh_cache: true,
            cache_duration: Duration::from_secs(7 * 24 * 60 * 60),
            cache_dir: project_paths::default_cache_dir(),
            enable_logging: true,
            log_level: String::from("error"),
            log_file: project_paths::default_log_file(),
        }
    }
}

impl UserConfig {
    fn figment(config_file: &Path) -> Figment {
        Figment::from(Serialized::defaults(Self::default()))
            .merge(Toml::file(config_file))
            .merge(Env::prefixed(format!("{}_", project_env_name()).as_str()))
    }

    pub(super) fn build(config_file: &Path) -> Result<Self> {
        Ok(Self::figment(config_file).extract()?)
    }

    pub(crate) fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}

#[allow(clippy::too_many_lines)]
pub fn default_config_toml() -> String {
    // File paths have to be computed at runtime because of differences between operating systems, if nothing else.
    let def = UserConfig::default();
    format!(
        r#"
# Whether to cache parsed options to disk
use_cache = true

# Whether to automatically refresh cache
auto_refresh_cache = true

# The duration to keep cached results around for before automatically refreshing, if auto_refresh_cache = true.
# Examples of valid duration specifications: "1week", "10days 2hours", "1d 2h 3m"
# For all options see https://docs.rs/humantime/latest/humantime/fn.parse_duration.html
cache_duration = "1week"

# Directory in which to store cached results
# Note that in TOML, strings in "double quotes" (basic strings) and in 'single quotes' (liteal strings) behave differently: certain characters like the backslash must be escaped in basic strings, but not in literal strings ('\').
cache_dir = '{}'

# Whether to enable logging to file (mostly useful for debugging during development)
enable_logging = true

# Which events to emit to the log.
# Syntax: https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html#example-syntax
log_level = "error"

# Location of the log file, if used.
log_file = '{}'

### Config sources ###
# Each [[sources]] entry defines a separate config source and corresponding tab in nox.
# The order of entries here determines the order the tabs are displayed in nox.
#
# Every source has a `kind` describing how documentation is obtained:
#   - "options-json": Nix module options.json (the stable nox-docs contract).
#                     Set `url` (remote .json/.json.zst) or `path` (local file).
#   - "nix-eval":     Evaluate Nix to produce an options.json (`flake` + optional
#                     `attr` and `modules`). Useful for custom modules / exact versions.
#   - "nixos-render-docs-html": Legacy DocBook XHTML from nixos-render-docs
#                     (the classic single-page option manuals).
# If `kind` is omitted it is inferred from the other fields.

[[sources]]
# The name of the entry. This will be displayed as the title of the corresponding tab,
# but otherwise has no function.
name = "Nix-Darwin"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/nix-darwin.json.zst"
doc_base_url = "https://nix-darwin.github.io/nix-darwin/manual/index.html"
version = "26.11"

[[sources]]
name = "NixOS"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/nixos-unstable.json.zst"
doc_base_url = "https://nixos.org/manual/nixos/stable/options"
version_url = "https://nixos.org/manual/nixos/stable/"

[[sources]]
# The "NixOS Unstable" name currently triggers special behaviour to fix links to the source
# of each configuration option.
# Namely, leading up to each new NixOS stable release, the Unstable documentation switches to
# linking to the new stable branch of the github.com/nixos/nixpkgs repo before that stable branch
# has been created, resulting in HTTP 404 errors.
# As a special case, for a source with the name "NixOS Unstable", if a substring of the form "release-\d{{2}}\.\d{{2}}"
# (e.g. "release-25.11") is detected in links to the source code defining a given option,
# it is replaced with "nixos-unstable".
name = "NixOS Unstable"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/nixos-unstable.json.zst"
doc_base_url = "https://nixos.org/manual/nixos/unstable/options"
version_url = "https://nixos.org/manual/nixos/unstable/"

[[sources]]
name = "Home Manager"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/home-manager.json.zst"
doc_base_url = "https://nix-community.github.io/home-manager/options/home-manager"
doc_url_style = "home-manager-split"
version_url = "https://nix-community.github.io/home-manager/"

[[sources]]
name = "Home Manager NixOS"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/home-manager-nixos.json.zst"
doc_base_url = "https://nix-community.github.io/home-manager/options/nixos"
doc_url_style = "home-manager-split"
version_url = "https://nix-community.github.io/home-manager/"

[[sources]]
name = "Home Manager Nix-Darwin"
kind = "options-json"
url = "https://github.com/madsbv/nox-docs/releases/latest/download/home-manager-nix-darwin.json.zst"
doc_base_url = "https://nix-community.github.io/home-manager/options/nix-darwin"
doc_url_style = "home-manager-split"
version_url = "https://nix-community.github.io/home-manager/"

[[sources]]
# Nix language builtins are published as an mdBook page, not module options.json,
# so this entry uses the legacy HTML backend.
name = "Nix Built-ins"
kind = "nixos-render-docs-html"
url = "https://nix.dev/manual/nix/2.28/language/builtins.html"

# Example: look up options for your own modules via Nix evaluation
# [[sources]]
# name = "My NixOS"
# kind = "nix-eval"
# flake = "github:NixOS/nixpkgs/nixos-unstable"
# modules = ["/etc/nixos/configuration.nix"]

# Example: load a locally produced options.json (e.g. from nixosOptionsDoc)
# [[sources]]
# name = "Local dump"
# kind = "options-json"
# path = "/path/to/options.json"
"#,
        def.cache_dir.display(),
        def.log_file.display()
    )
}

#[cfg(test)]
mod tests;
