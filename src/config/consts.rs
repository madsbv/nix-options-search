use super::user_config::{DocUrlStyle, SourceConfig, SourceKind};
use std::sync::LazyLock;

fn source(name: &str) -> SourceConfig {
    SourceConfig {
        name: name.to_string(),
        ..SourceConfig::default()
    }
}

fn options_json(name: &str, asset: &str) -> SourceConfig {
    SourceConfig {
        kind: Some(SourceKind::OptionsJson),
        url: format!(
            "https://github.com/madsbv/nox-docs/releases/latest/download/{asset}.json.zst"
        ),
        ..source(name)
    }
}

pub static NIX_DARWIN: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some("https://nix-darwin.github.io/nix-darwin/manual/index.html".to_string()),
    version: Some("26.11".to_string()),
    ..options_json("Nix-Darwin", "nix-darwin")
});

pub static NIX_OS: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some("https://nixos.org/manual/nixos/stable/options".to_string()),
    version_url: Some("https://nixos.org/manual/nixos/stable/".to_string()),
    ..options_json("NixOS", "nixos-unstable")
});

pub static NIXOS_UNSTABLE: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some("https://nixos.org/manual/nixos/unstable/options".to_string()),
    version_url: Some("https://nixos.org/manual/nixos/unstable/".to_string()),
    ..options_json("NixOS Unstable", "nixos-unstable")
});

pub static HOMEMANAGER: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some(
        "https://nix-community.github.io/home-manager/options/home-manager".to_string(),
    ),
    doc_url_style: Some(DocUrlStyle::HomeManagerSplit),
    version_url: Some("https://nix-community.github.io/home-manager/".to_string()),
    ..options_json("Home Manager", "home-manager")
});

pub static HOMEMANAGER_NIXOS: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some("https://nix-community.github.io/home-manager/options/nixos".to_string()),
    doc_url_style: Some(DocUrlStyle::HomeManagerSplit),
    version_url: Some("https://nix-community.github.io/home-manager/".to_string()),
    ..options_json("Home Manager NixOS", "home-manager-nixos")
});

pub static HOMEMANAGER_NIX_DARWIN: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    doc_base_url: Some(
        "https://nix-community.github.io/home-manager/options/nix-darwin".to_string(),
    ),
    doc_url_style: Some(DocUrlStyle::HomeManagerSplit),
    version_url: Some("https://nix-community.github.io/home-manager/".to_string()),
    ..options_json("Home Manager Nix-Darwin", "home-manager-nix-darwin")
});

pub static NIX_BUILTINS: LazyLock<SourceConfig> = LazyLock::new(|| SourceConfig {
    kind: Some(SourceKind::NixosRenderDocsHtml),
    url: "https://nix.dev/manual/nix/2.28/language/builtins.html".to_string(),
    ..source("Nix Built-ins")
});

pub static BUILTIN_SOURCES: LazyLock<[&'static SourceConfig; 7]> = LazyLock::new(|| {
    [
        &NIX_DARWIN,
        &NIX_OS,
        &NIXOS_UNSTABLE,
        &HOMEMANAGER,
        &HOMEMANAGER_NIXOS,
        &HOMEMANAGER_NIX_DARWIN,
        &NIX_BUILTINS,
    ]
});
