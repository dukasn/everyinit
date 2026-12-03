// Copyright (C) 2026 Eduardo Marques Santos
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, version 3.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn evin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_evin"))
}

fn output_text(output: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn write_workspace(root: &Path, tasks: &str) {
    fs::create_dir_all(root.join(".evin")).unwrap();
    fs::write(
        root.join(".evin/workspace.flow"),
        format!(
            "workspace:\n  name: cross-platform-e2e\n  version: \"0.1.0\"\nstages: [Test]\ntasks:\n{tasks}"
        ),
    )
    .unwrap();
}

#[test]
fn init_supports_a_destination_with_spaces() {
    let temp = tempdir().unwrap();
    let destination = temp.path().join("project with spaces");
    fs::create_dir(&destination).unwrap();

    let output = evin()
        .current_dir(temp.path())
        .arg("init")
        .arg("--workspace")
        .arg(&destination)
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", output_text(&output));
    assert!(destination.join(".evin/workspace.flow").is_file());
}

#[test]
fn discovery_commands_emit_valid_file_uris() {
    let temp = tempdir().unwrap();
    let workspace = temp
        .path()
        .join("cross-platform-renderer-path-segment-long-enough-to-exceed-terminal-width")
        .join("workspace with spaces");
    write_workspace(
        &workspace,
        "  inspect:\n    stage: Test\n    cwd: nested directory\n    run: pwd\n",
    );
    fs::create_dir(workspace.join("nested directory")).unwrap();

    let manifest = workspace
        .join(".evin/workspace.flow")
        .canonicalize()
        .unwrap();
    let cwd = workspace.join("nested directory").canonicalize().unwrap();
    let manifest_uri = url::Url::from_file_path(manifest).unwrap().to_string();
    let cwd_uri = url::Url::from_file_path(cwd).unwrap().to_string();
    assert!(
        manifest_uri.len() > 80,
        "fixture URI must exceed fallback width"
    );
    assert!(cwd_uri.len() > 80, "fixture URI must exceed fallback width");

    for args in [&["list"][..], &["explain", "inspect"], &["check"]] {
        let output = evin().current_dir(&workspace).args(args).output().unwrap();
        assert!(output.status.success(), "{}", output_text(&output));
        let rendered = output_text(&output);
        assert!(rendered.contains("file:///"), "{rendered}");
        assert!(
            rendered
                .lines()
                .any(|line| line.starts_with("✓  Resolving configuration  →")),
            "{rendered}"
        );
        assert!(!rendered.contains("file://file://"), "{rendered}");
        assert_uri_has_no_backslashes(&rendered);
        // File URIs are copyable tokens. Require them to remain contiguous in
        // captured output, regardless of runner OS or terminal width.
        let expected_uri = if args[0] == "explain" {
            &cwd_uri
        } else {
            &manifest_uri
        };
        assert!(rendered.contains(expected_uri), "{rendered}");
    }
}

#[test]
fn terminal_commands_report_configuration_failures_in_the_resolution_phase() {
    let temp = tempdir().unwrap();
    fs::create_dir_all(temp.path().join(".evin")).unwrap();
    fs::write(
        temp.path().join(".evin/workspace.flow"),
        "#!evin/v1\nworkspae:\n  name: broken-workspace\n  version: \"1.0.0\"\n",
    )
    .unwrap();

    for args in [
        &["list"][..],
        &["explain", "lint"][..],
        &["check"][..],
        &["run", "lint"][..],
        &["sync"][..],
        &["list", "--debug"][..],
    ] {
        let output = evin().current_dir(temp.path()).args(args).output().unwrap();
        let rendered = output_text(&output);
        assert_eq!(output.status.code(), Some(1), "{rendered}");
        assert!(rendered.contains("workspae:"), "{rendered}");
        if args[0] == "run" {
            assert!(rendered.contains("> [run:lint]"), "{rendered}");
            assert!(
                rendered.contains("code=issue-yaml-parse-failed"),
                "{rendered}"
            );
            assert!(
                rendered.contains("[task:resolve]        error"),
                "{rendered}"
            );
            assert!(
                rendered.contains("\\ [run:lint]            failed"),
                "{rendered}"
            );
            assert!(
                rendered.contains("location=.evin/workspace.flow:2:1"),
                "{rendered}"
            );
            assert!(rendered.contains("2 | workspae:"), "{rendered}");
        } else {
            assert!(rendered.contains("Resolving configuration"), "{rendered}");
            assert!(rendered.contains("workspace.flow:2:1"), "{rendered}");
            assert!(
                !rendered.contains("✓  Resolving configuration  →"),
                "{rendered}"
            );
            assert!(rendered.contains("Execution failed"), "{rendered}");
        }
        if args[0] == "check" {
            assert!(rendered.matches("workspae:").count() >= 2, "{rendered}");
        } else {
            assert_eq!(rendered.matches("workspae:").count(), 1, "{rendered}");
        }
        if args.contains(&"--debug") {
            assert!(rendered.contains("execution:"), "{rendered}");
            assert!(rendered.contains("debug=true"), "{rendered}");
        }
    }
}

#[test]
fn run_parse_errors_suggest_schema_keys_and_keep_debug_context_in_order() {
    let temp = tempdir().unwrap();
    fs::create_dir_all(temp.path().join(".evin/release")).unwrap();
    fs::write(
        temp.path().join(".evin/workspace.flow"),
        "workspace:\n  name: diagnostic-test\n  version: \"0.1.0\"\n  include:\n    release: .evin/release/ci.flow\nstages: [Publish]\ntasks: {}\n",
    )
    .unwrap();
    fs::write(
        temp.path().join(".evin/release/ci.flow"),
        "#!evin/v1\nnamespace:\n  name: ci\n  description: \"CI automation\"\n\ntasks:\n  require:\n    stage: Publish\n    descrption: \"Require successful CI\"\n",
    )
    .unwrap();

    let output = evin()
        .current_dir(temp.path())
        .args(["run", "lint", "--debug", "--verbose"])
        .output()
        .unwrap();
    let rendered = output_text(&output);
    assert_eq!(output.status.code(), Some(1), "{rendered}");
    assert!(
        rendered.contains("location=.evin/release/ci.flow:9:5"),
        "{rendered}"
    );
    assert!(
        rendered.contains("unknown field `descrption`"),
        "{rendered}"
    );
    assert!(
        rendered.contains("did you mean `description`?"),
        "{rendered}"
    );
    assert!(
        rendered.contains("9 |     descrption: \"Require successful CI\""),
        "{rendered}"
    );
    assert!(rendered.contains("expected one of"), "{rendered}");

    let position = |needle: &str| {
        rendered
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle}: {rendered}"))
    };
    assert!(position("[E_107]") < position("error    code=issue-yaml-parse-failed"));
    assert!(position("code=issue-yaml-parse-failed") < position("unknown field `descrption`"));
    assert!(position("did you mean `description`?") < position("[E_501]"));
    assert!(position("[E_501]") < position("\\ [task:resolve]"));
    let run_failure = rendered
        .lines()
        .find(|line| line.contains("\\ [run:lint]") && line.contains("failed"))
        .expect("run failure row");
    assert!(
        run_failure.contains("code=issue-yaml-parse-failed"),
        "{run_failure}"
    );
    assert!(!run_failure.contains("reason=failed"), "{run_failure}");

    let compact = evin()
        .current_dir(temp.path())
        .args(["run", "lint", "--debug"])
        .output()
        .unwrap();
    let compact_rendered = output_text(&compact);
    assert_eq!(compact.status.code(), Some(1), "{compact_rendered}");
    assert!(
        !compact_rendered.contains("expected one of"),
        "{compact_rendered}"
    );
    assert!(
        compact_rendered.contains("did you mean `description`?"),
        "{compact_rendered}"
    );
}

#[test]
fn terminal_output_uses_the_evin_ansi_palette() {
    let temp = tempdir().unwrap();
    fs::create_dir_all(temp.path().join(".evin")).unwrap();
    fs::write(
        temp.path().join(".evin/workspace.flow"),
        "#!evin/v1\nworkspae:\n  name: broken-workspace\n  version: \"1.0.0\"\n",
    )
    .unwrap();

    let output = evin()
        .current_dir(temp.path())
        .env("EVIN_TAPE", "1")
        .env_remove("NO_COLOR")
        .args(["run", "lint"])
        .output()
        .unwrap();
    let rendered = output_text(&output);
    assert_eq!(output.status.code(), Some(1), "{rendered}");
    assert!(rendered.contains("\u{1b}[97m"), "{rendered}");
    assert!(rendered.contains("\u{1b}[91m"), "{rendered}");
}

#[test]
fn run_honors_cwd_and_inherited_environment() {
    let temp = tempdir().unwrap();
    let workspace = temp.path().join("workspace with spaces");
    write_workspace(
        &workspace,
        "  create-artifact:\n    stage: Test\n    cwd: nested directory\n    env: [E2E_VALUE]\n    run: printf \"$E2E_VALUE\" > result.txt\n",
    );
    let nested = workspace.join("nested directory");
    fs::create_dir(&nested).unwrap();

    let output = evin()
        .current_dir(&workspace)
        .env("E2E_VALUE", "portable-value")
        .args(["run", "create-artifact"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", output_text(&output));
    assert_eq!(
        fs::read_to_string(nested.join("result.txt")).unwrap(),
        "portable-value"
    );
}

#[test]
fn focused_run_ignores_an_unrelated_invalid_action() {
    let temp = tempdir().unwrap();
    let workspace = temp.path().join("workspace with spaces");
    write_workspace(
        &workspace,
        "  selected:\n    stage: Test\n    run: printf ok > selected.txt\n  broken:\n    stage: Test\n    steps:\n      - uses: evin/docs@v1\n        with:\n          source_dir: docs\n          tile: Docs\n",
    );

    let run = evin()
        .current_dir(&workspace)
        .args(["run", "selected"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", output_text(&run));
    assert_eq!(
        fs::read_to_string(workspace.join("selected.txt")).unwrap(),
        "ok"
    );

    let check = evin()
        .current_dir(&workspace)
        .arg("check")
        .output()
        .unwrap();
    assert!(!check.status.success(), "{}", output_text(&check));
    assert!(output_text(&check).contains("tile"));
}

#[test]
fn failed_target_returns_the_evin_failure_status() {
    let temp = tempdir().unwrap();
    let workspace = temp.path().join("workspace with spaces");
    write_workspace(&workspace, "  fail:\n    stage: Test\n    run: exit 23\n");

    let output = evin()
        .current_dir(&workspace)
        .args(["run", "fail"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1), "{}", output_text(&output));
    let rendered = output_text(&output);
    assert!(rendered.contains("fail"));
    assert!(
        rendered.contains("code=issue-task-exit-failed"),
        "{rendered}"
    );
    assert!(!rendered.contains("reason=failed"), "{rendered}");
}

#[cfg(windows)]
fn assert_uri_has_no_backslashes(output: &str) {
    for token in output
        .split_whitespace()
        .filter(|token| token.contains("file://"))
    {
        assert!(!token.contains('\\'), "invalid file URI: {token}");
    }
}

#[cfg(not(windows))]
fn assert_uri_has_no_backslashes(_output: &str) {}

#[test]
fn check_rejects_outputs_from_transitive_dependencies_without_running_tasks() {
    let temp = tempdir().unwrap();
    write_workspace(
        temp.path(),
        r#"  bump:
    stage: Test
    run: echo must-not-run > executed
  changelog:
    stage: Test
    needs: [bump]
  prepare:
    stage: Test
    needs: [changelog]
    steps:
      - uses: evin/changelog@v1
        with:
          path: CHANGELOG.md
          version: "${bump.version}"
"#,
    );
    let output = evin()
        .current_dir(temp.path())
        .arg("check")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", output_text(&output));
    let text = output_text(&output);
    assert!(text.contains("direct dependency"), "{text}");
    assert!(text.contains("bump"), "{text}");
    assert!(text.contains("needs:"), "{text}");
    assert!(!temp.path().join("executed").exists());
    assert!(!temp.path().join("CHANGELOG.md").exists());
}
