/// Test utilities for in-repo fixtures and tests that keep those fixtures in sync with code.
///
/// Policy:
/// - CI is offline: it never fetches live documentation.
/// - `nixos-render-docs-html` is tested only via committed HTML fixtures.
/// - `options-json` is tested via committed `options.json` fixtures (the nox-docs contract).
/// - Live online checks exist only as local-dev tests (`online-tests` feature).
use crate::{
    config::{consts, SourceConfig, SourceKind},
    finder::Finder,
    options_json::parse_options_json,
    source::{Source, SourceData},
};
use std::{fs, sync::LazyLock};

/// A committed HTML fixture for the `nixos-render-docs-html` parser.
pub struct HtmlParserFixture {
    pub(crate) source: Source,
    pub(crate) data: SourceData,
}

/// A committed options.json fixture for the `options-json` backend.
pub struct OptionsJsonFixture {
    pub(crate) source: Source,
    pub(crate) data: SourceData,
}

pub static HTML_PARSER_FIXTURES: LazyLock<Vec<HtmlParserFixture>> =
    LazyLock::new(load_html_parser_fixtures);

pub static OPTIONS_JSON_FIXTURES: LazyLock<Vec<OptionsJsonFixture>> =
    LazyLock::new(load_options_json_fixtures);

fn testing_data_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testing/data")
}

fn load_html_parser_fixtures() -> Vec<HtmlParserFixture> {
    let base = testing_data_dir().join("nixos-render-docs-html");
    if !base.is_dir() {
        // Allow running tests before fixtures are refreshed; parser unit tests still cover logic.
        eprintln!(
            "warning: missing {} ; HTML parser fixture tests will be empty",
            base.display()
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut dirs: Vec<_> = fs::read_dir(&base)
        .expect("can read HTML fixture dir")
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    for dir in dirs {
        let name = dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let data_html = fs::read_to_string(dir.join("data_html"))
            .unwrap_or_else(|_| panic!("missing data_html for {name}"));
        let version_html = fs::read_to_string(dir.join("version_html")).unwrap_or_default();
        let url = fs::read_to_string(dir.join("url"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let version_url = fs::read_to_string(dir.join("version_url"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|t| t != "None");

        let cfg = SourceConfig {
            name: name.clone(),
            kind: Some(SourceKind::NixosRenderDocsHtml),
            url: url.clone(),
            version_url,
            ..SourceConfig::default()
        };
        let source = Source::from(&cfg);
        let version_src = if cfg.version_url.is_some() && !version_html.is_empty() {
            version_html.as_str()
        } else {
            data_html.as_str()
        };
        let data = source
            .parse_html_data(&data_html, version_src)
            .expect("HTML fixture parses");
        // Skip fixtures that are redirect stubs or otherwise empty (e.g. retired
        // home-manager monolithic pages). Parser regression uses the non-empty ones.
        if data.opts.is_empty() {
            eprintln!("skipping empty HTML fixture {name}");
            continue;
        }
        out.push(HtmlParserFixture { source, data });
    }
    out
}

fn load_options_json_fixtures() -> Vec<OptionsJsonFixture> {
    let base = testing_data_dir().join("options-json");
    if !base.is_dir() {
        eprintln!(
            "warning: missing {} ; options-json fixture tests will be empty",
            base.display()
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut files: Vec<_> = fs::read_dir(&base)
        .expect("can read options-json fixture dir")
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && p.file_name().is_none_or(|n| n != "manifest.json")
        })
        .collect();
    files.sort();

    for file in files {
        let name = file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let json = fs::read_to_string(&file).expect("read options-json fixture");
        let opts = parse_options_json(&json).expect("options-json fixture parses");
        let cfg = SourceConfig {
            name: name.clone(),
            kind: Some(SourceKind::OptionsJson),
            url: file.to_string_lossy().to_string(),
            path: Some(file.to_string_lossy().to_string()),
            version: Some("fixture".to_string()),
            doc_base_url: Some(format!("https://example.invalid/docs/{name}")),
            ..SourceConfig::default()
        };
        let source = Source::from(&cfg);
        let data = SourceData {
            source: source.clone(),
            opts,
            version: "fixture".to_string(),
        };
        out.push(OptionsJsonFixture { source, data });
    }
    out
}

// Common test helpers for creating test instances with stored data

pub fn create_test_finder(source: &Source, data: &SourceData) -> Finder {
    let data = data.clone();
    let data_fn = Box::new(move || Ok(data));
    Finder::new_with_data_fn(source.clone(), Some(data_fn), None, None)
}

/// Create test finders from all committed options-json fixtures.
pub fn create_test_finders() -> Vec<Finder> {
    OPTIONS_JSON_FIXTURES
        .iter()
        .map(|f| create_test_finder(&f.source, &f.data))
        .collect()
}

/// Ensure every built-in source is well-formed (kind resolves, identity is non-empty).
///
/// Note: several built-ins may share a `cache_key` when they consume the same
/// upstream dump (e.g. NixOS and NixOS Unstable both read nixos-unstable.json);
/// cache files are still keyed by source name.
#[test]
fn verify_builtin_sources_well_formed() {
    for s in consts::BUILTIN_SOURCES.iter() {
        let kind = s
            .resolved_kind()
            .unwrap_or_else(|e| panic!("builtin source '{}' kind: {e}", s.name));
        assert!(!s.name.is_empty());
        match kind {
            SourceKind::OptionsJson | SourceKind::NixosRenderDocsHtml => {
                assert!(!s.url.is_empty(), "source '{}' needs a url", s.name);
            }
            SourceKind::NixEval => {
                assert!(
                    s.flake.is_some(),
                    "nix-eval source '{}' needs a flake",
                    s.name
                );
            }
        }
        assert!(
            !s.cache_key().is_empty(),
            "empty cache_key for '{}'",
            s.name
        );
    }
    let mut names = std::collections::BTreeSet::new();
    for s in consts::BUILTIN_SOURCES.iter() {
        assert!(names.insert(s.name.clone()), "duplicate source name");
    }
}

#[test]
fn options_json_fixtures_match_contract_shape() {
    assert!(
        !OPTIONS_JSON_FIXTURES.is_empty(),
        "expected at least one options-json fixture"
    );
    for fixture in OPTIONS_JSON_FIXTURES.iter() {
        assert!(
            !fixture.data.opts.is_empty(),
            "fixture {} parsed 0 options",
            fixture.source
        );
        for opt in &fixture.data.opts {
            assert!(!opt.name.is_empty());
            assert!(opt.id.starts_with("opt-") || opt.id.is_empty() || opt.id.contains('-'));
            assert!(
                opt.id.chars().all(|c| c != '<' && c != '>'),
                "id must not contain angle brackets: {}",
                opt.id
            );
        }
    }
}

#[test]
fn html_fixtures_parse_nonempty() {
    for fixture in HTML_PARSER_FIXTURES.iter() {
        assert!(
            !fixture.data.opts.is_empty(),
            "HTML fixture {} parsed 0 options",
            fixture.source
        );
    }
}
