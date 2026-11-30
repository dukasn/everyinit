// Copyright (C) 2026 Eduardo Marques Santos
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, version 3.

use super::config::{
    Config, FileMetadata, Relation, RelationOperator, SpecialFileKind, Trigger, TriggerKind,
    VerifyAttribute,
};
use evin_action_sdk::packaging::{
    PackageContext, PackageEntry, PackageEntryKind, PackagingError, PreparedEntryKind,
};
use rpm::{
    BuildConfig, Dependency, DependencyFlags, FileOptions, FileVerifyFlags, PackageBuilder,
    Scriptlet,
};
use std::io::{self, Write};

pub(super) fn write(
    output: &mut dyn Write,
    config: &Config,
    version: &str,
    revision: u32,
    context: &PackageContext,
    scripts: &[(String, Vec<u8>)],
) -> Result<(), PackagingError> {
    let arch = rpm_arch(config.architecture);
    let mut builder = PackageBuilder::new(
        &config.package.name,
        version,
        &config.license,
        arch,
        &config.package.summary,
    );
    builder.release(revision.to_string());
    let epoch = u32::try_from(context.epoch)
        .map_err(|_| PackagingError::InvalidEpoch(context.epoch.to_string()))?;
    builder.using_config(BuildConfig::v4().source_date(epoch));
    if let Some(epoch) = config.epoch {
        builder.epoch(epoch);
    }
    if let Some(description) = &config.description {
        builder.description(description);
    }
    if let Some(homepage) = &config.package.homepage {
        builder.url(homepage);
    }
    if let Some(vendor) = &config.vendor {
        builder.vendor(vendor);
    }
    if let Some(group) = &config.group {
        builder.group(group);
    }
    if let Some(vcs) = &config.vcs {
        builder.vcs(vcs);
    }
    if let Some(build_host) = &config.build_host {
        builder.build_host(build_host);
    }
    if let Some(cookie) = &config.cookie {
        builder.cookie(cookie);
    }
    builder.packager(&config.package.maintainer);
    for entry in &config.changelog {
        builder.add_changelog_entry(&entry.author, &entry.text, entry.timestamp);
    }

    for entry in &context.entries {
        let metadata = config
            .files
            .iter()
            .find(|file| package_path(&file.path) == entry.path);
        let directory = config
            .directories
            .iter()
            .find(|directory| package_path(&directory.path) == entry.path);
        let (user, group, mode) = if let Some(directory) = directory {
            (
                directory.user.clone(),
                directory.group.clone(),
                directory.mode.unwrap_or(entry.mode as u16),
            )
        } else {
            (
                metadata.and_then(|file| file.user.clone()),
                metadata.and_then(|file| file.group.clone()),
                metadata
                    .and_then(|file| file.mode)
                    .unwrap_or(entry.mode as u16),
            )
        };
        let shared_entry = PackageEntry {
            path: entry.path.clone(),
            kind: match entry.kind {
                PreparedEntryKind::File => PackageEntryKind::File,
                PreparedEntryKind::Directory => PackageEntryKind::Directory,
            },
            data: entry.data.clone(),
            mode: u32::from(mode),
            mtime: entry.mtime,
            user,
            group,
        };
        let options = file_options(&shared_entry, metadata)?;
        match shared_entry.kind {
            PackageEntryKind::File => {
                builder
                    .with_file_contents(shared_entry.data, options)
                    .map_err(encoder_error)?;
            }
            PackageEntryKind::Directory => {
                builder.with_dir_entry(options).map_err(encoder_error)?;
            }
            _ => unreachable!("prepared payload entries are files or directories"),
        }
    }
    for directory in &config.directories {
        if context.entries.iter().any(|entry| {
            entry.path == package_path(&directory.path)
                && entry.kind == PreparedEntryKind::Directory
        }) {
            continue;
        }
        let mut options = FileOptions::dir(&directory.path);
        if let Some(mode) = directory.mode {
            options = options.permissions(mode);
        }
        if let Some(user) = &directory.user {
            options = options.user(user);
        }
        if let Some(group) = &directory.group {
            options = options.group(group);
        }
        builder.with_dir_entry(options).map_err(encoder_error)?;
    }
    for link in &config.symlinks {
        let mut options = FileOptions::symlink(&link.path, &link.target);
        if let Some(user) = &link.user {
            options = options.user(user);
        }
        if let Some(group) = &link.group {
            options = options.group(group);
        }
        builder.with_symlink(options).map_err(encoder_error)?;
    }
    for special in &config.special_files {
        let mut options = match special.kind {
            SpecialFileKind::Fifo => FileOptions::fifo(&special.path),
            SpecialFileKind::CharacterDevice => FileOptions::character_device(
                &special.path,
                special.major.unwrap_or(0),
                special.minor.unwrap_or(0),
            ),
            SpecialFileKind::BlockDevice => FileOptions::block_device(
                &special.path,
                special.major.unwrap_or(0),
                special.minor.unwrap_or(0),
            ),
            SpecialFileKind::Socket => FileOptions::socket(&special.path),
        };
        if let Some(mode) = special.mode {
            options = options.permissions(mode);
        }
        if let Some(user) = &special.user {
            options = options.user(user);
        }
        if let Some(group) = &special.group {
            options = options.group(group);
        }
        builder.with_special_file(options).map_err(encoder_error)?;
    }
    for ghost in &config.ghosts {
        let mut options = if ghost.directory {
            FileOptions::ghost_dir(&ghost.path)
        } else {
            FileOptions::ghost(&ghost.path)
        };
        if let Some(mode) = ghost.mode {
            options = options.permissions(mode);
        }
        if let Some(user) = &ghost.user {
            options = options.user(user);
        }
        if let Some(group) = &ghost.group {
            options = options.group(group);
        }
        builder.with_ghost(options).map_err(encoder_error)?;
    }

    for (name, body) in scripts {
        let body = String::from_utf8(body.clone()).map_err(|error| {
            PackagingError::Archive(io::Error::other(format!(
                "script {name} is not UTF-8: {error}"
            )))
        })?;
        let script = Scriptlet::new(body).prog(vec!["/bin/sh"]);
        match name.as_str() {
            "pre" => {
                builder.pre_install_script(script);
            }
            "post" => {
                builder.post_install_script(script);
            }
            "preun" => {
                builder.pre_uninstall_script(script);
            }
            "postun" => {
                builder.post_uninstall_script(script);
            }
            "pretrans" => {
                builder.pre_trans_script(script);
            }
            "posttrans" => {
                builder.post_trans_script(script);
            }
            "preuntrans" => {
                builder.pre_untrans_script(script);
            }
            "postuntrans" => {
                builder.post_untrans_script(script);
            }
            "verify" => {
                builder.verify_script(script);
            }
            _ => {}
        }
    }
    for relation in &config.requires {
        builder.requires(dependency(relation));
    }
    for relation in &config.provides {
        builder.provides(dependency(relation));
    }
    for relation in &config.conflicts {
        builder.conflicts(dependency(relation));
    }
    for relation in &config.obsoletes {
        builder.obsoletes(dependency(relation));
    }
    for relation in &config.recommends {
        builder.recommends(dependency(relation));
    }
    for relation in &config.suggests {
        builder.suggests(dependency(relation));
    }
    for relation in &config.supplements {
        builder.supplements(dependency(relation));
    }
    for relation in &config.enhances {
        builder.enhances(dependency(relation));
    }
    for relation in &config.order_with_requires {
        builder.order_with_requires(dependency(relation));
    }
    for (index, trigger) in config.triggers.iter().enumerate() {
        let trigger_name = format!("trigger-{index}");
        let body = scripts
            .iter()
            .find(|(name, _)| name == &trigger_name)
            .and_then(|(_, body)| String::from_utf8(body.clone()).ok())
            .ok_or_else(|| {
                PackagingError::Archive(io::Error::other(format!(
                    "trigger script '{}' was not loaded as UTF-8",
                    trigger.script
                )))
            })?;
        let condition = trigger_condition(trigger);
        let script = Scriptlet::new(body).prog(vec!["/bin/sh"]);
        match trigger.kind {
            TriggerKind::In => {
                builder.trigger_in(&trigger.target, condition, script);
            }
            TriggerKind::Un => {
                builder.trigger_un(&trigger.target, condition, script);
            }
            TriggerKind::Postun => {
                builder.trigger_postun(&trigger.target, condition, script);
            }
            TriggerKind::Prein => {
                builder.trigger_prein(&trigger.target, condition, script);
            }
            TriggerKind::FileIn => {
                builder.file_trigger_in(&trigger.target, condition, script);
            }
            TriggerKind::FileUn => {
                builder.file_trigger_un(&trigger.target, condition, script);
            }
            TriggerKind::FilePostun => {
                builder.file_trigger_postun(&trigger.target, condition, script);
            }
            TriggerKind::TransFileIn => {
                builder.trans_file_trigger_in(&trigger.target, condition, script);
            }
            TriggerKind::TransFileUn => {
                builder.trans_file_trigger_un(&trigger.target, condition, script);
            }
            TriggerKind::TransFilePostun => {
                builder.trans_file_trigger_postun(&trigger.target, condition, script);
            }
        }
    }
    let package = builder.build().map_err(encoder_error)?;
    let mut output = output;
    package.write(&mut output).map_err(encoder_error)
}

fn file_options(
    entry: &PackageEntry,
    metadata: Option<&FileMetadata>,
) -> Result<FileOptions, PackagingError> {
    let rpm_path = format!("/{}", entry.path.trim_start_matches('/'));
    let mut options = match &entry.kind {
        PackageEntryKind::File => FileOptions::new(&rpm_path).permissions(entry.mode as u16),
        PackageEntryKind::Directory => FileOptions::dir(&rpm_path).permissions(entry.mode as u16),
        _ => return Err(PackagingError::InvalidPath(entry.path.clone())),
    };
    if let Some(user) = &entry.user {
        options = options.user(user);
    }
    if let Some(group) = &entry.group {
        options = options.group(group);
    }
    if let Some(metadata) = metadata {
        if let Some(caps) = &metadata.capabilities {
            options = options.caps(caps).map_err(encoder_error)?;
        }
        if metadata.doc {
            options = options.doc();
        }
        if metadata.config {
            options = options.config();
        }
        if metadata.noreplace {
            options = options.noreplace();
        }
        if metadata.missingok {
            options = options.missingok();
        }
        if metadata.license {
            options = options.license();
        }
        if metadata.artifact {
            options = options.artifact();
        }
        if !metadata.verify.is_empty() {
            let mut flags = FileVerifyFlags::NONE;
            for verify in &metadata.verify {
                flags |= match verify {
                    VerifyAttribute::Filedigest => FileVerifyFlags::FILEDIGEST,
                    VerifyAttribute::Filesize => FileVerifyFlags::FILESIZE,
                    VerifyAttribute::Linkto => FileVerifyFlags::LINKTO,
                    VerifyAttribute::User => FileVerifyFlags::USER,
                    VerifyAttribute::Group => FileVerifyFlags::GROUP,
                    VerifyAttribute::Mtime => FileVerifyFlags::MTIME,
                    VerifyAttribute::Mode => FileVerifyFlags::MODE,
                    VerifyAttribute::Rdev => FileVerifyFlags::RDEV,
                    VerifyAttribute::Caps => FileVerifyFlags::CAPS,
                };
            }
            options = options.verify(flags);
        }
    }
    Ok(options.into())
}

fn package_path(path: &str) -> String {
    let normalized = if path.starts_with('/') {
        evin_action_sdk::packaging::normalize_install_dir(path)
    } else {
        evin_action_sdk::packaging::normalize_archive_path(path)
    };
    normalized.unwrap_or_else(|_| path.to_owned())
}

fn dependency(relation: &Relation) -> Dependency {
    let version = relation.version.as_deref().unwrap_or_default();
    match (relation.operator, relation.version.as_ref()) {
        (_, None) => Dependency::any(&relation.name),
        (Some(RelationOperator::Equal), Some(_)) => Dependency::eq(&relation.name, version),
        (Some(RelationOperator::Less), Some(_)) => Dependency::less(&relation.name, version),
        (Some(RelationOperator::LessEqual), Some(_)) => {
            Dependency::less_eq(&relation.name, version)
        }
        (Some(RelationOperator::Greater), Some(_)) => Dependency::greater(&relation.name, version),
        (Some(RelationOperator::GreaterEqual), Some(_)) => {
            Dependency::greater_eq(&relation.name, version)
        }
        (None, Some(_)) => Dependency::any(&relation.name),
    }
}

fn trigger_condition(trigger: &Trigger) -> Option<(DependencyFlags, &str)> {
    let version = trigger.version.as_deref()?;
    let flags = match trigger.operator? {
        RelationOperator::Equal => DependencyFlags::EQUAL,
        RelationOperator::Less => DependencyFlags::LESS,
        RelationOperator::LessEqual => DependencyFlags::LESS | DependencyFlags::EQUAL,
        RelationOperator::Greater => DependencyFlags::GREATER,
        RelationOperator::GreaterEqual => DependencyFlags::GREATER | DependencyFlags::EQUAL,
    };
    Some((flags, version))
}

pub(super) fn rpm_arch(architecture: evin_action_sdk::packaging::LinuxArch) -> &'static str {
    use evin_action_sdk::packaging::LinuxArch::*;
    match architecture {
        X86_64 => "x86_64",
        Aarch64 => "aarch64",
        X86 => "i686",
        Armv7 => "armv7hl",
        Riscv64 => "riscv64",
        Ppc64le => "ppc64le",
        S390x => "s390x",
        Noarch => "noarch",
    }
}

fn encoder_error(error: impl std::fmt::Display) -> PackagingError {
    PackagingError::Archive(io::Error::other(error.to_string()))
}
