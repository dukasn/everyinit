// Copyright (C) 2026 Eduardo Marques Santos
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, version 3.

use evin_action_sdk::{package_action::PackageIdentity, packaging::LinuxArch};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub output_dir: String,
    pub architecture: LinuxArch,
    pub release: String,
    pub package: PackageIdentity,
    pub license: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub vendor: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub vcs: Option<String>,
    #[serde(default)]
    pub build_host: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub changelog: Vec<ChangelogEntry>,
    #[serde(default)]
    pub epoch: Option<u32>,
    #[serde(default)]
    pub requires: Vec<Relation>,
    #[serde(default)]
    pub provides: Vec<Relation>,
    #[serde(default)]
    pub conflicts: Vec<Relation>,
    #[serde(default)]
    pub obsoletes: Vec<Relation>,
    #[serde(default)]
    pub recommends: Vec<Relation>,
    #[serde(default)]
    pub suggests: Vec<Relation>,
    #[serde(default)]
    pub supplements: Vec<Relation>,
    #[serde(default)]
    pub enhances: Vec<Relation>,
    #[serde(default)]
    pub order_with_requires: Vec<Relation>,
    #[serde(default)]
    pub files: Vec<FileMetadata>,
    #[serde(default)]
    pub directories: Vec<DirectoryEntry>,
    #[serde(default)]
    pub symlinks: Vec<SymlinkEntry>,
    #[serde(default)]
    pub special_files: Vec<SpecialFileEntry>,
    #[serde(default)]
    pub ghosts: Vec<GhostEntry>,
    #[serde(default)]
    pub scriptlets: Scriptlets,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Relation {
    pub name: String,
    #[serde(default)]
    pub operator: Option<RelationOperator>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangelogEntry {
    pub author: String,
    pub text: String,
    pub timestamp: u32,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RelationOperator {
    Equal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileMetadata {
    pub path: String,
    #[serde(default)]
    pub mode: Option<u16>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub capabilities: Option<String>,
    #[serde(default)]
    pub doc: bool,
    #[serde(default)]
    pub config: bool,
    #[serde(default)]
    pub noreplace: bool,
    #[serde(default)]
    pub missingok: bool,
    #[serde(default)]
    pub license: bool,
    #[serde(default)]
    pub artifact: bool,
    #[serde(default)]
    pub verify: Vec<VerifyAttribute>,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum VerifyAttribute {
    Filedigest,
    Filesize,
    Linkto,
    User,
    Group,
    Mtime,
    Mode,
    Rdev,
    Caps,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DirectoryEntry {
    pub path: String,
    #[serde(default)]
    pub mode: Option<u16>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SymlinkEntry {
    pub path: String,
    pub target: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpecialFileEntry {
    pub path: String,
    pub kind: SpecialFileKind,
    #[serde(default)]
    pub mode: Option<u16>,
    #[serde(default)]
    pub major: Option<u8>,
    #[serde(default)]
    pub minor: Option<u8>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SpecialFileKind {
    Fifo,
    CharacterDevice,
    BlockDevice,
    Socket,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GhostEntry {
    pub path: String,
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub mode: Option<u16>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scriptlets {
    pub pre: Option<String>,
    pub post: Option<String>,
    pub preun: Option<String>,
    pub postun: Option<String>,
    pub pretrans: Option<String>,
    pub posttrans: Option<String>,
    pub preuntrans: Option<String>,
    pub postuntrans: Option<String>,
    pub verify: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trigger {
    pub kind: TriggerKind,
    pub target: String,
    pub script: String,
    #[serde(default)]
    pub operator: Option<RelationOperator>,
    #[serde(default)]
    pub version: Option<String>,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TriggerKind {
    In,
    Un,
    Postun,
    Prein,
    FileIn,
    FileUn,
    FilePostun,
    TransFileIn,
    TransFileUn,
    TransFilePostun,
}
