//! Parse Nix module `options.json` dumps (see the nox-docs `options-json-v1` contract)
//! into [`OptText`] values used by search and display.
//!
//! This format is produced by `nixosOptionsDoc` / `lib.optionAttrSetToDocList` and is
//! the stable intermediate used by NixOS, nix-darwin, and home-manager documentation
//! pipelines.

use crate::parsing::OptText;
use color_eyre::eyre::{ensure, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One entry of an `options.json` object. All fields except those listed as required
/// are optional to stay compatible with older and newer nixpkgs dumps.
#[derive(Debug, Clone, Deserialize)]
pub struct JsonOption {
    /// Attribute path components (for example `["programs", "git", "enable"]`).
    #[allow(dead_code)]
    pub(crate) loc: Vec<String>,
    /// `CommonMark` (usually) description.
    pub(crate) description: String,
    /// Human-readable type.
    #[serde(default)]
    pub(crate) r#type: String,
    #[serde(default)]
    pub(crate) default: Option<JsonValue>,
    #[serde(default)]
    pub(crate) example: Option<JsonValue>,
    /// Declaration sites. Newer dumps use `{name, url}`; older dumps use bare strings.
    #[serde(default)]
    pub(crate) declarations: Vec<JsonDeclaration>,
    #[serde(default)]
    #[allow(dead_code)]
    pub(crate) related_packages: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum JsonDeclaration {
    Named { name: String, url: Option<String> },
    Path(String),
}

impl JsonDeclaration {
    fn name(&self) -> &str {
        match self {
            Self::Named { name, .. } => name,
            Self::Path(path) => path,
        }
    }

    fn url(&self) -> Option<&str> {
        match self {
            Self::Named { url, .. } => url.as_deref().filter(|u| !u.is_empty()),
            Self::Path(_) => None,
        }
    }
}

/// Default/example payloads. Newer nixpkgs wraps these in `{_type, text}` objects.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum JsonValue {
    Literal {
        #[serde(rename = "_type")]
        #[allow(dead_code)]
        kind: String,
        text: String,
    },
    String(String),
    Other(serde_json::Value),
}

impl JsonValue {
    fn to_display_text(&self) -> String {
        match self {
            Self::Literal { text, .. } => text.clone(),
            Self::String(s) => s.clone(),
            Self::Other(v) => serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()),
        }
    }
}

/// Map of option name → option. Option names are the object keys (dotted), not `loc`.
pub type OptionsJsonMap = BTreeMap<String, JsonOption>;

/// Parse an `options.json` document into `OptText` rows ready for fuzzy search.
pub fn parse_options_json(text: &str) -> Result<Vec<OptText>> {
    let map: OptionsJsonMap = serde_json::from_str(text)?;
    ensure!(!map.is_empty(), "options.json contained no options");
    Ok(map
        .into_iter()
        .map(|(name, opt)| option_to_text(name, opt))
        .collect())
}

fn option_to_text(name: String, opt: JsonOption) -> OptText {
    let declared_by = opt
        .declarations
        .iter()
        .map(|d| d.name().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let declared_by_urls = opt
        .declarations
        .iter()
        .filter_map(|d| d.url().map(str::to_string))
        .collect();

    let default = opt.default.map(|v| v.to_display_text()).unwrap_or_default();
    let example = opt.example.map(|v| v.to_display_text()).unwrap_or_default();

    OptText {
        // Anchor used in official HTML manuals (`nixos-render-docs --anchor-style legacy`).
        id: option_anchor(&name),
        name,
        description: markdown_to_text(&opt.description),
        var_type: opt.r#type,
        default,
        example,
        declared_by,
        declared_by_urls,
    }
}

/// Build the HTML anchor id for an option name, matching `nixos-render-docs`
/// `--anchor-style legacy --anchor-prefix opt-`.
pub fn option_anchor(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|c| if c == '<' || c == '>' { '_' } else { c })
        .collect();
    format!("opt-{sanitized}")
}

/// Lightweight `CommonMark` → plain text for `TUI` display.
///
/// Options descriptions are Markdown; we strip the most common markup so the
/// TUI shows readable text without pulling in a full Markdown renderer.
pub fn markdown_to_text(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut in_code_block = false;
    for line in md.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        let line = if in_code_block {
            line.to_string()
        } else {
            strip_inline_markdown(line)
        };
        out.push_str(&line);
        out.push('\n');
    }
    out.trim().to_string()
}

fn strip_inline_markdown(line: &str) -> String {
    let mut s = line.to_string();
    // [text](url) -> text
    s = strip_links(&s);
    // `code` -> code
    s = s.replace("``", "").replace('`', "");
    // **bold** / __bold__ -> bold
    s = s.replace("**", "").replace("__", "");
    // *em* / _em_ -> em (single markers only)
    s = replace_char_pairs(&s, '*', '*');
    s = replace_char_pairs(&s, '_', '_');
    // > quote -> quote
    s = s.trim_start_matches('>').trim_start().to_string();
    // heading markers
    s = s.trim_start_matches('#').trim_start().to_string();
    // list markers
    if s.starts_with("- ") || s.starts_with("* ") {
        s = s[2..].to_string();
    }
    s.trim_end().to_string()
}

fn strip_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close) = s[i..].find("](") {
                let text_start = i + 1;
                let text_end = i + close;
                if let Some(url_end) = s[text_end + 2..].find(')') {
                    out.push_str(&s[text_start..text_end]);
                    i = text_end + 2 + url_end + 1;
                    continue;
                }
            }
        }
        let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&s[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn replace_char_pairs(s: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(s.len());
    let mut open_seen = false;
    for c in s.chars() {
        if c == open {
            open_seen = !open_seen;
            continue;
        }
        if c == close {
            continue;
        }
        out.push(c);
    }
    let _ = open_seen;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "programs.git.enable": {
        "loc": ["programs", "git", "enable"],
        "description": "Whether to enable Git.\n",
        "type": "boolean",
        "default": { "_type": "literalExpression", "text": "false" },
        "example": { "_type": "literalExpression", "text": "true" },
        "declarations": [
          { "name": "<home-manager/modules/programs/git.nix>", "url": "https://example.com/git.nix" }
        ],
        "readOnly": false
      },
      "fileSystems.<name>.options": {
        "loc": ["fileSystems", "<name>", "options"],
        "description": "Options used to **mount** the file system.\n\nSee [docs](https://example.com/docs).",
        "type": "list of string",
        "default": { "_type": "literalExpression", "text": "[ \"defaults\" ]" },
        "declarations": ["nixos/modules/tasks/filesystems.nix"]
      },
      "_module.args": {
        "loc": ["_module", "args"],
        "description": "Extra args.",
        "type": "lazy attribute set",
        "declarations": [{ "name": "lib/modules.nix" }]
      }
    }"#;

    #[test]
    fn parses_sample_options() {
        let opts = parse_options_json(SAMPLE).expect("sample parses");
        assert_eq!(opts.len(), 3);

        let git = opts
            .iter()
            .find(|o| o.name == "programs.git.enable")
            .expect("git.enable");
        assert_eq!(git.id, "opt-programs.git.enable");
        assert_eq!(git.var_type, "boolean");
        assert_eq!(git.default, "false");
        assert_eq!(git.example, "true");
        assert_eq!(git.declared_by, "<home-manager/modules/programs/git.nix>");
        assert_eq!(
            git.declared_by_urls,
            vec!["https://example.com/git.nix".to_string()]
        );

        let fs = opts
            .iter()
            .find(|o| o.name == "fileSystems.<name>.options")
            .expect("fileSystems option present");
        assert_eq!(fs.id, "opt-fileSystems._name_.options");
        assert_eq!(fs.declared_by, "nixos/modules/tasks/filesystems.nix");
        assert!(fs.declared_by_urls.is_empty());
        assert!(fs.description.contains("mount"));
        assert!(!fs.description.contains("**"));
        assert!(fs.description.contains("docs"));
        assert!(!fs.description.contains("]("));
    }

    #[test]
    fn rejects_empty_and_invalid() {
        assert!(parse_options_json("{}").is_err());
        assert!(parse_options_json("[]").is_err());
        assert!(parse_options_json("not json").is_err());
    }

    #[test]
    fn anchor_replaces_angle_brackets() {
        assert_eq!(option_anchor("a.<name>.b"), "opt-a._name_.b");
        assert_eq!(option_anchor("plain.name"), "opt-plain.name");
    }

    #[test]
    fn markdown_strips_common_markup() {
        assert_eq!(markdown_to_text("Hello **world**"), "Hello world");
        assert_eq!(markdown_to_text("# Title\n\n- item"), "Title\n\nitem");
        assert_eq!(
            markdown_to_text("See [here](https://x.test/a) now"),
            "See here now"
        );
        assert_eq!(markdown_to_text("```\ncode line\n```"), "code line");
    }
}
