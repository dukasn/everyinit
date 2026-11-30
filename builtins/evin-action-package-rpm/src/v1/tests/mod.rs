// Copyright (C) 2026 Eduardo Marques Santos
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, version 3.

use super::action::rpm_version;
use super::writer;
use evin_action_sdk::packaging::{PackageContext, PreparedEntry, PreparedEntryKind};

#[test]
fn semver_pre_release_maps_to_rpm_tilde_ordering() {
    assert_eq!(rpm_version("0.2.5-canary").unwrap(), "0.2.5~canary");
    assert_eq!(rpm_version("1.2.3").unwrap(), "1.2.3");
    assert_eq!(
        rpm_version("1.2.3-alpha.1+build.5").unwrap(),
        "1.2.3~alpha.1+build.5"
    );
}

#[test]
fn malformed_or_invalid_rpm_versions_are_rejected() {
    assert!(rpm_version("v1.2.3").is_err());
    assert!(rpm_version("1.2.3-canary.foo$").is_err());
    let error = super::action::rpm_version_diagnostic(rpm_version("v1.2.3").unwrap_err());
    assert_eq!(
        error.code.key,
        evin_diagnostic::IssueCode::new("rpm-version-invalid")
            .arg("version", "invalid")
            .key
    );
}

#[test]
fn architectures_map_to_rpm_labels() {
    use evin_action_sdk::packaging::LinuxArch::*;
    assert_eq!(super::writer::rpm_arch(X86_64), "x86_64");
    assert_eq!(super::writer::rpm_arch(Aarch64), "aarch64");
    assert_eq!(super::writer::rpm_arch(X86), "i686");
    assert_eq!(super::writer::rpm_arch(Armv7), "armv7hl");
    assert_eq!(super::writer::rpm_arch(Riscv64), "riscv64");
    assert_eq!(super::writer::rpm_arch(Ppc64le), "ppc64le");
    assert_eq!(super::writer::rpm_arch(S390x), "s390x");
    assert_eq!(super::writer::rpm_arch(Noarch), "noarch");
}

#[test]
fn strict_config_accepts_relations_and_trigger_families() {
    let config = serde_json::json!({
        "output_dir": "dist", "architecture": "x86_64", "release": "${release:state.release}",
        "package": {"name":"demo", "summary":"Demo", "maintainer":"Team", "payload":[{"source":"bin/demo","strip_prefix":"bin","destination":"/usr/bin"}]},
        "license":"MIT", "requires":[{"name":"libfoo", "operator":"greater_equal", "version":"2.1"}],
        "triggers":[{"kind":"file_postun", "target":"/usr/lib/demo", "script":"scripts/trigger.sh"}]
    });
    let parsed: super::config::Config = serde_json::from_value(config).unwrap();
    assert_eq!(parsed.triggers.len(), 1);
    assert_eq!(parsed.requires[0].version.as_deref(), Some("2.1"));
}

#[test]
fn strict_config_rejects_unknown_fields() {
    let config = serde_json::json!({
        "output_dir":"dist", "architecture":"x86_64", "release":"${release:state.release}",
        "package":{"name":"demo", "summary":"Demo", "maintainer":"Team", "payload":[{"source":"x","strip_prefix":".","destination":"/usr/bin"}]},
        "license":"MIT", "rpm_magic":true
    });
    assert!(serde_json::from_value::<super::config::Config>(config).is_err());
}

#[test]
fn malformed_capabilities_and_modes_fail_runtime_validation() {
    let config: super::config::Config = serde_json::from_value(serde_json::json!({
        "output_dir":"dist", "architecture":"x86_64", "release":"${release:state.release}",
        "package":{"name":"demo", "summary":"Demo", "maintainer":"Team", "payload":[{"source":"x","strip_prefix":".","destination":"/usr/bin"}]},
        "license":"MIT", "files":[{"path":"/usr/bin/x", "capabilities":"not-a-capability"}],
        "directories":[{"path":"/var/lib/demo", "mode":65535}]
    })).unwrap();
    let error = super::action::validate(&config).unwrap_err();
    assert_eq!(
        error.code.key,
        evin_diagnostic::IssueCode::new("rpm-file-capability-invalid")
            .arg("error", "invalid")
            .key
    );
}

#[test]
fn rpm_validation_diagnostics_are_stable_and_localized() {
    let mut relation = valid_config();
    relation.requires.push(super::config::Relation {
        name: "libfoo".into(),
        operator: Some(super::config::RelationOperator::GreaterEqual),
        version: None,
    });
    assert_eq!(
        super::action::validate(&relation).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("rpm-relation-invalid")
            .arg("field", "requires")
            .key
    );

    let mut mode = valid_config();
    mode.directories.push(super::config::DirectoryEntry {
        path: "/var/lib/demo".into(),
        mode: Some(0o10000),
        user: None,
        group: None,
    });
    assert_eq!(
        super::action::validate(&mode).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("rpm-file-mode-invalid")
            .arg("field", "directories.mode")
            .key
    );

    let mut device = valid_config();
    device.special_files.push(super::config::SpecialFileEntry {
        path: "/dev/demo".into(),
        kind: super::config::SpecialFileKind::CharacterDevice,
        major: Some(1),
        minor: None,
        mode: None,
        user: None,
        group: None,
    });
    assert_eq!(
        super::action::validate(&device).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("rpm-device-numbers-required").key
    );

    let mut trigger = valid_config();
    trigger.triggers.push(super::config::Trigger {
        kind: super::config::TriggerKind::Prein,
        target: "bash".into(),
        script: "scripts/trigger.sh".into(),
        operator: Some(super::config::RelationOperator::GreaterEqual),
        version: None,
    });
    assert_eq!(
        super::action::validate(&trigger).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("rpm-trigger-condition-invalid").key
    );

    let mut file = valid_config();
    file.files.push(super::config::FileMetadata {
        path: "/usr/bin/missing".into(),
        mode: None,
        user: None,
        group: None,
        capabilities: None,
        doc: false,
        config: false,
        noreplace: false,
        missingok: false,
        license: false,
        artifact: false,
        verify: Vec::new(),
    });
    let source_paths = std::collections::BTreeSet::from(["usr/bin/demo"]);
    assert_eq!(
        super::action::validate_file_metadata_paths(&file.files, &source_paths, true)
            .unwrap_err()
            .code
            .key,
        evin_diagnostic::IssueCode::new("rpm-file-metadata-path-missing")
            .arg("path", "/usr/bin/missing")
            .key
    );

    let mut metadata = valid_config();
    metadata.license.clear();
    assert_eq!(
        super::action::validate(&metadata).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("package-metadata-invalid")
            .arg("field", "license")
            .key
    );

    let mut collision = valid_config();
    collision.directories.extend([
        super::config::DirectoryEntry {
            path: "/var/lib/demo".into(),
            mode: None,
            user: None,
            group: None,
        },
        super::config::DirectoryEntry {
            path: "/var/lib/demo".into(),
            mode: None,
            user: None,
            group: None,
        },
    ]);
    assert_eq!(
        super::action::validate(&collision).unwrap_err().code.key,
        evin_diagnostic::IssueCode::new("package-path-collision")
            .arg("path", "/var/lib/demo")
            .key
    );
}

fn valid_config() -> super::config::Config {
    serde_json::from_value(serde_json::json!({
        "output_dir": "dist",
        "architecture": "x86_64",
        "release": "${release:state.release}",
        "package": {
            "name": "demo",
            "summary": "Demo",
            "maintainer": "Team",
            "payload": [{"source": "bin/demo", "strip_prefix": "bin", "destination": "/usr/bin"}]
        },
        "license": "MIT"
    }))
    .unwrap()
}

#[test]
fn writer_emits_deterministic_parseable_binary_rpm_with_modern_metadata() {
    let config: super::config::Config = serde_json::from_value(serde_json::json!({
        "output_dir":"dist", "architecture":"x86_64", "release":"${release:state.release}",
        "package":{"name":"demo", "summary":"Demo", "maintainer":"Team", "payload":[{"source":"x","strip_prefix":".","destination":"/usr/bin"}]},
        "license":"MIT", "description":"Demo package", "vendor":"Demo Vendor", "group":"Applications", "vcs":"https://example.invalid/demo.git", "build_host":"build.example.invalid", "cookie":"reproducible-build-1",
        "changelog":[{"author":"Demo Team <team@example.invalid> - 0.2.5-3", "text":"* Add RPM support\n* Fix package metadata", "timestamp":1700000000}],
        "requires":[{"name":"libfoo", "operator":"greater_equal", "version":"2.1"}],
        "files":[{"path":"/usr/bin/demo","mode":2541,"capabilities":"cap_net_bind_service=ep","config":true,"noreplace":true}],
        "directories":[{"path":"/var/lib/demo","mode":448}],
        "symlinks":[{"path":"/usr/bin/demo-link","target":"/usr/bin/demo"}],
        "ghosts":[{"path":"/var/log/demo.log"}],
        "special_files":[{"path":"/run/demo.fifo","kind":"fifo"},{"path":"/dev/demo-char","kind":"character_device","major":1,"minor":3},{"path":"/dev/demo-block","kind":"block_device","major":8,"minor":1},{"path":"/run/demo.sock","kind":"socket"}],
        "scriptlets":{"pre":"scripts/pre","post":"scripts/post","preun":"scripts/preun","postun":"scripts/postun","pretrans":"scripts/pretrans","posttrans":"scripts/posttrans","preuntrans":"scripts/preuntrans","postuntrans":"scripts/postuntrans","verify":"scripts/verify"},
        "triggers":[
            {"kind":"prein","target":"bash","script":"scripts/trigger"},
            {"kind":"in","target":"bash","script":"scripts/trigger"},
            {"kind":"un","target":"bash","script":"scripts/trigger"},
            {"kind":"postun","target":"bash","script":"scripts/trigger"},
            {"kind":"file_in","target":"/usr/share/demo","script":"scripts/trigger"},
            {"kind":"file_un","target":"/usr/share/demo","script":"scripts/trigger"},
            {"kind":"file_postun","target":"/usr/share/demo","script":"scripts/trigger"},
            {"kind":"trans_file_in","target":"/usr/share/demo","script":"scripts/trigger"},
            {"kind":"trans_file_un","target":"/usr/share/demo","script":"scripts/trigger"},
            {"kind":"trans_file_postun","target":"/usr/share/demo","script":"scripts/trigger"}
        ]
    })).unwrap();
    let context = PackageContext {
        epoch: 1_700_000_000,
        entries: vec![PreparedEntry {
            path: "usr/bin/demo".into(),
            kind: PreparedEntryKind::File,
            data: b"demo".to_vec(),
            mode: 0o755,
            mtime: 1_700_000_000,
            md5: None,
            sha256: None,
        }],
    };
    let scripts: Vec<(String, Vec<u8>)> = [
        "pre",
        "post",
        "preun",
        "postun",
        "pretrans",
        "posttrans",
        "preuntrans",
        "postuntrans",
        "verify",
    ]
    .into_iter()
    .map(|name| (name.to_string(), b"#!/bin/sh\ntrue\n".to_vec()))
    .collect();
    let mut scripts = scripts;
    for index in 0..config.triggers.len() {
        scripts.push((format!("trigger-{index}"), b"#!/bin/sh\ntrue\n".to_vec()));
    }
    let mut first = Vec::new();
    writer::write(&mut first, &config, "0.2.5~canary", 3, &context, &scripts).unwrap();
    let mut second = Vec::new();
    writer::write(&mut second, &config, "0.2.5~canary", 3, &context, &scripts).unwrap();
    assert_eq!(first, second);
    let mut package = rpm::Package::parse(&mut std::io::Cursor::new(first.as_slice())).unwrap();
    assert_eq!(
        package.canonical_filename().unwrap(),
        "demo-0.2.5~canary-3.x86_64.rpm"
    );
    assert_eq!(package.metadata.get_name().unwrap(), "demo");
    assert_eq!(package.metadata.get_version().unwrap(), "0.2.5~canary");
    assert_eq!(package.metadata.get_release().unwrap(), "3");
    assert_eq!(package.metadata.get_arch().unwrap(), "x86_64");
    assert_eq!(package.metadata.get_build_time().unwrap(), 1_700_000_000);
    assert_eq!(package.metadata.get_vendor().unwrap(), "Demo Vendor");
    assert_eq!(
        package.metadata.get_vcs().unwrap(),
        "https://example.invalid/demo.git"
    );
    assert_eq!(
        package.metadata.get_build_host().unwrap(),
        "build.example.invalid"
    );
    assert_eq!(
        package.metadata.get_cookie().unwrap(),
        "reproducible-build-1"
    );
    assert_eq!(package.metadata.get_changelog_entries().unwrap().len(), 1);
    assert!(package.check_digests().unwrap().result().is_ok());
    assert!(
        package
            .metadata
            .get_requires()
            .unwrap()
            .iter()
            .any(|dep| dep.to_string() == "libfoo >= 2.1")
    );
    assert_eq!(package.metadata.get_triggers().unwrap().len(), 4);
    assert_eq!(package.metadata.get_file_triggers().unwrap().len(), 3);
    assert_eq!(package.metadata.get_trans_file_triggers().unwrap().len(), 3);
    assert!(
        package
            .metadata
            .get_pre_install_script()
            .unwrap()
            .script
            .contains("true")
    );
    let files = package.metadata.get_file_entries().unwrap();
    let binary = files
        .iter()
        .find(|file| file.path().to_string_lossy() == "/usr/bin/demo")
        .unwrap();
    assert_eq!(u32::from(binary.modified_at()), 1_700_000_000);
    assert_eq!(binary.permissions(), 0o4755);
    assert_eq!(binary.caps(), Some("cap_net_bind_service=ep"));
    assert!(binary.flags().contains(rpm::FileFlags::CONFIG));
    assert!(binary.flags().contains(rpm::FileFlags::NOREPLACE));
    assert!(
        files
            .iter()
            .any(|file| file.path().to_string_lossy() == "/usr/bin/demo-link"
                && file.file_type() == rpm::FileType::SymbolicLink)
    );
    assert!(
        files
            .iter()
            .any(|file| file.path().to_string_lossy() == "/var/log/demo.log"
                && file.flags().contains(rpm::FileFlags::GHOST))
    );
    assert!(files.iter().any(|file| {
        file.path().to_string_lossy() == "/var/lib/demo" && file.file_type() == rpm::FileType::Dir
    }));
    for (path, kind) in [
        ("/run/demo.fifo", rpm::FileType::Fifo),
        ("/dev/demo-char", rpm::FileType::CharacterDevice),
        ("/dev/demo-block", rpm::FileType::BlockDevice),
        ("/run/demo.sock", rpm::FileType::Socket),
    ] {
        assert!(
            files
                .iter()
                .any(|file| file.path().to_string_lossy() == path && file.file_type() == kind),
            "missing file kind at {path}"
        );
    }
    package.decompress_payload().unwrap();
    assert!(package.payload.windows(4).any(|window| window == b"demo"));
}

#[test]
fn writer_handles_the_current_release_payload_layout() {
    use evin_action_sdk::packaging::SourceEntry;
    let files = [
        ("../../LICENSE", "usr/bin/evin", Some(0o755)),
        ("../../LICENSE", "usr/share/licenses/evin/LICENSE", None),
        (
            "../../THIRD_PARTY_NOTICES.md",
            "usr/share/doc/evin/THIRD_PARTY_NOTICES.md",
            None,
        ),
        (
            "../../LICENSES/CC-BY-4.0.txt",
            "usr/share/licenses/evin/LICENSES/CC-BY-4.0.txt",
            None,
        ),
        (
            "../../LICENSES/CC-BY-SA-4.0.txt",
            "usr/share/licenses/evin/LICENSES/CC-BY-SA-4.0.txt",
            None,
        ),
        (
            "../../LICENSES/GPL-3.0-only.txt",
            "usr/share/licenses/evin/LICENSES/GPL-3.0-only.txt",
            None,
        ),
        (
            "../../LICENSES/OFL-1.1.txt",
            "usr/share/licenses/evin/LICENSES/OFL-1.1.txt",
            None,
        ),
    ];
    let sources = files.iter().map(|(source, destination, mode)| SourceEntry {
        source: std::path::PathBuf::from(source),
        destination: (*destination).into(),
        mode: *mode,
    });
    let context = PackageContext::prepare(1_700_000_000, sources).unwrap();
    let config: super::config::Config = serde_json::from_value(serde_json::json!({
        "output_dir":"dist", "architecture":"x86_64", "release":"${release:state.release}",
        "package":{"name":"evin", "summary":"Evin workflow engine", "maintainer":"Everyinit contributors", "homepage":"https://everyinit.dev", "payload":[{"source":"LICENSE","strip_prefix":".","destination":"/usr/share/licenses/evin"}]},
        "license":"GPL-3.0-only"
    })).unwrap();
    let mut output = Vec::new();
    writer::write(&mut output, &config, "0.3.4", 1, &context, &[]).unwrap();
    rpm::Package::parse(&mut std::io::Cursor::new(output.as_slice())).unwrap();
}
