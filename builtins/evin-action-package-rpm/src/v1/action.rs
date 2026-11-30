// Copyright (C) 2026 Eduardo Marques Santos
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, version 3.

#![allow(clippy::result_large_err)]
use super::{
    config::{Config, SpecialFileKind, TriggerKind},
    writer,
};
use evin_action_sdk::{
    Action, ActionDescriptor, ActionFieldDescriptor, ActionFieldKind, ActionOutputDescriptor,
    PackageReleaseContract, RunnerContext, package_action, packaging,
};

const OUTPUTS: &[ActionOutputDescriptor] = &[
    ActionOutputDescriptor {
        name: "path",
        description: "Created RPM package path.",
    },
    ActionOutputDescriptor {
        name: "size",
        description: "Created RPM package size in bytes.",
    },
];
const FIELDS: &[ActionFieldDescriptor] = &[
    ActionFieldDescriptor {
        path: "output_dir",
        kind: ActionFieldKind::String,
        required: true,
        description: "Package output directory.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "architecture",
        kind: ActionFieldKind::String,
        required: true,
        description: "RPM target architecture.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "release",
        kind: ActionFieldKind::String,
        required: true,
        description: "Release JSON output from a prerequisite task.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package",
        kind: ActionFieldKind::Object,
        required: true,
        description: "Package identity and prepared payload.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package.name",
        kind: ActionFieldKind::String,
        required: true,
        description: "Canonical package and release-policy identity.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package.summary",
        kind: ActionFieldKind::String,
        required: true,
        description: "Short RPM summary.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package.maintainer",
        kind: ActionFieldKind::String,
        required: true,
        description: "RPM packager.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package.homepage",
        kind: ActionFieldKind::String,
        required: false,
        description: "Package homepage.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "package.payload",
        kind: ActionFieldKind::List,
        required: true,
        description: "Payload mappings resolved from task cwd.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "license",
        kind: ActionFieldKind::String,
        required: true,
        description: "RPM license expression.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "description",
        kind: ActionFieldKind::String,
        required: false,
        description: "Long package description.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "vendor",
        kind: ActionFieldKind::String,
        required: false,
        description: "RPM package vendor.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "group",
        kind: ActionFieldKind::String,
        required: false,
        description: "RPM package group.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "epoch",
        kind: ActionFieldKind::Integer,
        required: false,
        description: "Optional numeric RPM epoch.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "vcs",
        kind: ActionFieldKind::String,
        required: false,
        description: "Upstream source control URL.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "build_host",
        kind: ActionFieldKind::String,
        required: false,
        description: "Deterministic package build host metadata.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "cookie",
        kind: ActionFieldKind::String,
        required: false,
        description: "Build association cookie.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "changelog",
        kind: ActionFieldKind::List,
        required: false,
        description: "RPM changelog entries with explicit timestamps.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "requires",
        kind: ActionFieldKind::List,
        required: false,
        description: "Versioned RPM requirements.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "provides",
        kind: ActionFieldKind::List,
        required: false,
        description: "Provided package capabilities.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "conflicts",
        kind: ActionFieldKind::List,
        required: false,
        description: "Conflicting package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "obsoletes",
        kind: ActionFieldKind::List,
        required: false,
        description: "Obsoleted package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "recommends",
        kind: ActionFieldKind::List,
        required: false,
        description: "Recommended package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "suggests",
        kind: ActionFieldKind::List,
        required: false,
        description: "Suggested package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "supplements",
        kind: ActionFieldKind::List,
        required: false,
        description: "Supplemental package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "enhances",
        kind: ActionFieldKind::List,
        required: false,
        description: "Enhanced package relations.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "order_with_requires",
        kind: ActionFieldKind::List,
        required: false,
        description: "Ordering relations combined with requirements.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "files",
        kind: ActionFieldKind::List,
        required: false,
        description: "Per-file owners, capabilities, verification, and RPM flags.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "files.mode",
        kind: ActionFieldKind::Integer,
        required: false,
        description: "RPM file mode including special permission bits.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "files.user",
        kind: ActionFieldKind::String,
        required: false,
        description: "RPM file owner.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "files.group",
        kind: ActionFieldKind::String,
        required: false,
        description: "RPM file group.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "files.capabilities",
        kind: ActionFieldKind::String,
        required: false,
        description: "POSIX file capabilities.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "directories",
        kind: ActionFieldKind::List,
        required: false,
        description: "Explicit directory entries.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "symlinks",
        kind: ActionFieldKind::List,
        required: false,
        description: "Symbolic-link entries.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "special_files",
        kind: ActionFieldKind::List,
        required: false,
        description: "FIFO, device, and socket entries.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "ghosts",
        kind: ActionFieldKind::List,
        required: false,
        description: "Ghost file and directory ownership entries.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets",
        kind: ActionFieldKind::Object,
        required: false,
        description: "RPM install, transaction, and verification scriptlets.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.pre",
        kind: ActionFieldKind::String,
        required: false,
        description: "Pre-install scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.post",
        kind: ActionFieldKind::String,
        required: false,
        description: "Post-install scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.preun",
        kind: ActionFieldKind::String,
        required: false,
        description: "Pre-uninstall scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.postun",
        kind: ActionFieldKind::String,
        required: false,
        description: "Post-uninstall scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.pretrans",
        kind: ActionFieldKind::String,
        required: false,
        description: "Pre-transaction scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.posttrans",
        kind: ActionFieldKind::String,
        required: false,
        description: "Post-transaction scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.preuntrans",
        kind: ActionFieldKind::String,
        required: false,
        description: "Pre-uninstall transaction scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.postuntrans",
        kind: ActionFieldKind::String,
        required: false,
        description: "Post-uninstall transaction scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "scriptlets.verify",
        kind: ActionFieldKind::String,
        required: false,
        description: "Package verification scriptlet file.",
        condition: None,
    },
    ActionFieldDescriptor {
        path: "triggers",
        kind: ActionFieldKind::List,
        required: false,
        description: "Package, file, and transaction file triggers.",
        condition: None,
    },
];
const DESCRIPTOR: ActionDescriptor = ActionDescriptor {
    summary: "Create a reproducible modern binary RPM package.",
    fields: FIELDS,
    outputs: OUTPUTS,
};
const RELEASE_CONTRACT: PackageReleaseContract = PackageReleaseContract {
    package_name_path: "package.name",
    target: "rpm",
};

pub struct RpmPackageAction;

#[async_trait::async_trait]
impl Action for RpmPackageAction {
    fn editor_descriptor(&self) -> Option<&'static ActionDescriptor> {
        Some(&DESCRIPTOR)
    }
    fn package_release_contract(&self) -> Option<&'static PackageReleaseContract> {
        Some(&RELEASE_CONTRACT)
    }
    fn validate_config(
        &self,
        with: Option<&evin_flow::SpannedValue>,
    ) -> Result<(), evin_flow::ConfigError> {
        let config: Config = package_action::parse_config(with)?;
        validate(&config).map_err(package_action::diagnostic_to_config_error)
    }
    fn validate_task_config(
        &self,
        ctx: &evin_action_sdk::ActionValidationContext<'_>,
        with: Option<&evin_flow::SpannedValue>,
    ) -> Result<(), evin_flow::ConfigError> {
        let config: Config = package_action::parse_config(with)?;
        validate(&config).map_err(package_action::diagnostic_to_config_error)?;
        package_action::validate_release_reference_config(&config.release, ctx.needs)
    }
    async fn execute(
        &self,
        ctx: &RunnerContext,
        with: Option<evin_flow::SpannedValue>,
    ) -> Result<(), evin_diagnostic::Diagnostic> {
        let config: Config = ctx.load_config(with.as_ref()).map_err(|error| {
            error.into_diagnostic(evin_locales::t!("package-invalid-config-title"), None)
        })?;
        validate(&config)?;
        let (source_version, revision) =
            package_action::release_state(&config.release, &config.package.name, "rpm")?;
        let version = rpm_version(&source_version).map_err(rpm_version_diagnostic)?;
        let architecture = writer::rpm_arch(config.architecture);
        let filename = format!(
            "{}-{}-{}.{}.rpm",
            config.package.name, version, revision, architecture
        );
        let path = package_action::output_path(&config.output_dir, &filename);
        let sources = package_action::resolve_payloads(ctx, &config.package)?;
        let source_paths: std::collections::BTreeSet<_> = sources
            .iter()
            .map(|source| source.destination.as_str())
            .collect();
        for entry in config
            .symlinks
            .iter()
            .map(|entry| &entry.path)
            .chain(config.ghosts.iter().map(|entry| &entry.path))
            .chain(config.special_files.iter().map(|entry| &entry.path))
            .chain(config.directories.iter().map(|entry| &entry.path))
        {
            let normalized = rpm_package_path(entry)?;
            if source_paths.contains(normalized.as_str()) {
                return Err(evin_locales::diagnostic(
                    evin_diagnostic::IssueCode::new("package-path-collision")
                        .arg("path", normalized),
                ));
            }
        }
        validate_file_metadata_paths(&config.files, &source_paths, !sources.is_empty())?;
        let unresolved_inputs = config
            .package
            .payload
            .iter()
            .map(|mapping| mapping.source.clone())
            .collect();

        let mut definitions = Vec::<(String, String)>::new();
        for (name, source) in [
            ("pre", config.scriptlets.pre.as_ref()),
            ("post", config.scriptlets.post.as_ref()),
            ("preun", config.scriptlets.preun.as_ref()),
            ("postun", config.scriptlets.postun.as_ref()),
            ("pretrans", config.scriptlets.pretrans.as_ref()),
            ("posttrans", config.scriptlets.posttrans.as_ref()),
            ("preuntrans", config.scriptlets.preuntrans.as_ref()),
            ("postuntrans", config.scriptlets.postuntrans.as_ref()),
            ("verify", config.scriptlets.verify.as_ref()),
        ] {
            if let Some(source) = source {
                definitions.push((name.into(), source.clone()));
            }
        }
        for (index, trigger) in config.triggers.iter().enumerate() {
            definitions.push((format!("trigger-{index}"), trigger.script.clone()));
        }
        let refs: Vec<(&str, &str)> = definitions
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        let scripts = package_action::load_scripts(ctx, &refs)?;
        let trigger_map: Vec<(String, Vec<u8>)> = config
            .triggers
            .iter()
            .enumerate()
            .filter_map(|(i, _)| {
                scripts
                    .iter()
                    .find(|(name, _)| name == &format!("trigger-{i}"))
                    .cloned()
            })
            .collect();
        let all_scripts: Vec<(String, Vec<u8>)> = scripts.into_iter().chain(trigger_map).collect();
        let all_config = config;
        let version_owned = version.clone();
        packaging::publish_artifact(
            ctx,
            path,
            "rpm".into(),
            unresolved_inputs,
            sources,
            None,
            move |output, context| {
                writer::write(
                    output,
                    &all_config,
                    &version_owned,
                    revision,
                    context,
                    &all_scripts,
                )
            },
        )
        .await?;
        Ok(())
    }
}

pub(super) fn rpm_version(value: &str) -> Result<String, String> {
    let parsed = semver::Version::parse(value).map_err(|error| format!("{value}: {error}"))?;
    let mut result = format!("{}.{}.{}", parsed.major, parsed.minor, parsed.patch);
    if !parsed.pre.is_empty() {
        result.push('~');
        result.push_str(&parsed.pre.to_string());
    }
    if !parsed.build.is_empty() {
        result.push('+');
        result.push_str(&parsed.build.to_string());
    }
    if !result
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '~' | '^'))
    {
        return Err(format!("{value} maps to unsupported RPM label {result}"));
    }
    Ok(result)
}

pub(super) fn rpm_version_diagnostic(message: String) -> evin_diagnostic::Diagnostic {
    evin_locales::diagnostic(
        evin_diagnostic::IssueCode::new("rpm-version-invalid").arg("version", message),
    )
}

pub(super) fn validate_file_metadata_paths(
    files: &[super::config::FileMetadata],
    source_paths: &std::collections::BTreeSet<&str>,
    has_payload: bool,
) -> Result<(), evin_diagnostic::Diagnostic> {
    for file in files {
        let normalized = rpm_package_path(&file.path)?;
        if has_payload && !source_paths.contains(normalized.as_str()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("rpm-file-metadata-path-missing")
                    .arg("path", normalized),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate(config: &Config) -> Result<(), evin_diagnostic::Diagnostic> {
    package_action::validate_output_and_release(&config.output_dir, &config.release)?;
    package_action::validate_identity(&config.package)?;
    package_action::validate_metadata_string("license", &config.license)?;
    if let Some(description) = &config.description {
        package_action::validate_metadata_string("description", description)?;
    }
    for (field, value) in [
        ("vendor", config.vendor.as_deref()),
        ("group", config.group.as_deref()),
        ("vcs", config.vcs.as_deref()),
        ("build_host", config.build_host.as_deref()),
        ("cookie", config.cookie.as_deref()),
    ] {
        if let Some(value) = value {
            package_action::validate_metadata_string(field, value)?;
        }
    }
    for entry in &config.changelog {
        package_action::validate_metadata_string("changelog.author", &entry.author)?;
        if entry.text.trim().is_empty() || entry.text.contains(['\r', '\0']) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-metadata-invalid")
                    .arg("field", "changelog.text"),
            ));
        }
    }
    for (field, relations) in [
        ("requires", &config.requires),
        ("provides", &config.provides),
        ("conflicts", &config.conflicts),
        ("obsoletes", &config.obsoletes),
        ("recommends", &config.recommends),
        ("suggests", &config.suggests),
        ("supplements", &config.supplements),
        ("enhances", &config.enhances),
        ("order_with_requires", &config.order_with_requires),
    ] {
        for relation in relations {
            package_action::validate_metadata_string(field, &relation.name)?;
            match (&relation.operator, &relation.version) {
                (Some(_), Some(version)) => {
                    package_action::validate_metadata_string("relation.version", version)?
                }
                (None, None) => {}
                _ => {
                    return Err(evin_locales::diagnostic(
                        evin_diagnostic::IssueCode::new("rpm-relation-invalid").arg("field", field),
                    ));
                }
            }
        }
    }
    let mut paths = std::collections::BTreeSet::new();
    for file in &config.files {
        let path = rpm_package_path(&file.path)?;
        if !paths.insert(path.clone()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-path-collision").arg("path", path),
            ));
        }
        validate_mode("files.mode", file.mode)?;
        for (field, value) in [
            ("files.user", file.user.as_deref()),
            ("files.group", file.group.as_deref()),
        ] {
            if let Some(value) = value {
                package_action::validate_metadata_string(field, value)?;
            }
        }
        if let Some(capabilities) = &file.capabilities {
            rpm::FileOptions::new(&file.path)
                .caps(capabilities)
                .map_err(|error| {
                    evin_locales::diagnostic(
                        evin_diagnostic::IssueCode::new("rpm-file-capability-invalid")
                            .arg("error", error.to_string()),
                    )
                })?;
        }
    }
    for entry in &config.directories {
        let path = rpm_package_path(&entry.path)?;
        if !paths.insert(path.clone()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-path-collision").arg("path", path),
            ));
        }
        validate_mode("directories.mode", entry.mode)?;
        for (field, value) in [
            ("directories.user", entry.user.as_deref()),
            ("directories.group", entry.group.as_deref()),
        ] {
            if let Some(value) = value {
                package_action::validate_metadata_string(field, value)?;
            }
        }
    }
    for entry in &config.symlinks {
        let path = rpm_package_path(&entry.path)?;
        if entry.target.contains('\0') || !paths.insert(path.clone()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-path-collision").arg("path", path),
            ));
        }
        package_action::validate_metadata_string("symlinks.target", &entry.target)?;
        for (field, value) in [
            ("symlinks.user", entry.user.as_deref()),
            ("symlinks.group", entry.group.as_deref()),
        ] {
            if let Some(value) = value {
                package_action::validate_metadata_string(field, value)?;
            }
        }
    }
    for entry in &config.ghosts {
        let path = rpm_package_path(&entry.path)?;
        if !paths.insert(path.clone()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-path-collision").arg("path", path),
            ));
        }
        validate_mode("ghosts.mode", entry.mode)?;
        for (field, value) in [
            ("ghosts.user", entry.user.as_deref()),
            ("ghosts.group", entry.group.as_deref()),
        ] {
            if let Some(value) = value {
                package_action::validate_metadata_string(field, value)?;
            }
        }
    }
    for entry in &config.special_files {
        let path = rpm_package_path(&entry.path)?;
        if !paths.insert(path.clone()) {
            return Err(evin_locales::diagnostic(
                evin_diagnostic::IssueCode::new("package-path-collision").arg("path", path),
            ));
        }
        validate_mode("special_files.mode", entry.mode)?;
        for (field, value) in [
            ("special_files.user", entry.user.as_deref()),
            ("special_files.group", entry.group.as_deref()),
        ] {
            if let Some(value) = value {
                package_action::validate_metadata_string(field, value)?;
            }
        }
        if matches!(
            entry.kind,
            SpecialFileKind::CharacterDevice | SpecialFileKind::BlockDevice
        ) && (entry.major.is_none() || entry.minor.is_none())
        {
            return Err(evin_locales::diagnostic(evin_diagnostic::IssueCode::new(
                "rpm-device-numbers-required",
            )));
        }
    }
    for trigger in &config.triggers {
        package_action::validate_metadata_string("trigger.target", &trigger.target)?;
        package_action::validate_script_path(&trigger.script)?;
        if trigger.version.is_some() != trigger.operator.is_some() {
            return Err(evin_locales::diagnostic(evin_diagnostic::IssueCode::new(
                "rpm-trigger-condition-invalid",
            )));
        }
        if matches!(
            trigger.kind,
            TriggerKind::FileIn
                | TriggerKind::FileUn
                | TriggerKind::FilePostun
                | TriggerKind::TransFileIn
                | TriggerKind::TransFileUn
                | TriggerKind::TransFilePostun
        ) {
            rpm_package_path(&trigger.target)?;
        }
    }
    for script in [
        &config.scriptlets.pre,
        &config.scriptlets.post,
        &config.scriptlets.preun,
        &config.scriptlets.postun,
        &config.scriptlets.pretrans,
        &config.scriptlets.posttrans,
        &config.scriptlets.preuntrans,
        &config.scriptlets.postuntrans,
        &config.scriptlets.verify,
    ]
    .into_iter()
    .flatten()
    {
        package_action::validate_script_path(script)?;
    }
    Ok(())
}

fn validate_mode(field: &str, mode: Option<u16>) -> Result<(), evin_diagnostic::Diagnostic> {
    if mode.is_some_and(|mode| mode > 0o7777) {
        return Err(evin_locales::diagnostic(
            evin_diagnostic::IssueCode::new("rpm-file-mode-invalid").arg("field", field),
        ));
    }
    Ok(())
}

fn rpm_package_path(path: &str) -> Result<String, evin_diagnostic::Diagnostic> {
    if !path.starts_with('/') {
        return Err(evin_diagnostic::Diagnostic::from(
            packaging::PackagingError::InvalidPath(path.to_owned()),
        ));
    }
    packaging::normalize_install_dir(path).map_err(evin_diagnostic::Diagnostic::from)
}
