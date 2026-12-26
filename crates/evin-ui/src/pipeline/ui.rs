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

use super::event::UIEvent;
use super::state::{PendingLog, PipelineState};
use crate::render::{
    COLOR_DIM, Layout, Logger, Mode, OutputBackend, SPINNER_TEXT_MIN_LIFETIME_MS, Spinner,
    StderrBackend, UI_OUTPUT_MIN_DELAY_MS, command_detail, format_duration,
};
use std::collections::VecDeque;
use std::sync::Arc;

pub struct TerminalPresenter {
    pub spin: Spinner,
    pub logger: Logger,
    pub backend: Arc<dyn OutputBackend>,
    last_spinner_update: Option<std::time::Instant>,
}

impl TerminalPresenter {
    pub fn new(backend: Arc<dyn OutputBackend>) -> Self {
        let layout = Layout::current();
        Self {
            spin: Spinner::with_backend(layout, backend.clone()),
            logger: Logger::new(layout, backend.clone()),
            backend,
            last_spinner_update: None,
        }
    }

    pub async fn handle_immediate_events(&mut self, state: &PipelineState, event: &UIEvent) {
        match event {
            UIEvent::PipelineStart { message } => {
                if state.watch_scope.is_none() {
                    self.spin.start(message);
                }
            }
            UIEvent::ItemStarted { .. } => {
                if state.verbose || state.watch_scope.is_some() {
                    self.spin.clear().await;
                    return;
                }
                if !self.spin.is_running() {
                    self.spin.start("");
                }
                self.update_spinner_msg(state, true);
                return;
            }
            UIEvent::Progress { message } => {
                self.spin.set_message(message);
            }
            UIEvent::Diagnostic { item_name, .. } => {
                if !state.tracker.is_running(item_name) {
                    self.spin.clear().await;
                }
            }
            UIEvent::PipelineState { success } => {
                if *success {
                    self.spin.stop().await;
                } else {
                    self.spin.clear().await;
                }
            }
            UIEvent::WatchIdle { message, .. } => {
                if state.watch_scope.is_none() {
                    if !self.spin.is_running() {
                        self.spin.start(message);
                    } else {
                        self.spin
                            .set_message_with_timer(message, std::time::Instant::now());
                        self.spin.unclear();
                    }
                    return;
                }
            }
            UIEvent::WatchStarted { .. } => {
                self.spin.stop().await;
                return;
            }
            _ => {}
        }

        self.update_spinner_msg(state, false);
    }

    pub async fn tick(&mut self, state: &mut PipelineState, flushing: bool) {
        let mut popped = false;
        while let Some(line) = state.pending_output.front() {
            let _ = line;
            self.spin.clear().await;
            let line = state.pending_output.pop_front().unwrap();
            popped = true;
            match &line.log {
                PendingLog::Header {
                    version,
                    mode,
                    os,
                    arch,
                    shell,
                } => {
                    self.logger.header(version, mode, os, arch, shell).await;
                }
                PendingLog::WorkspaceHeader { version, workspace } => {
                    self.logger.workspace_header(version, workspace).await;
                }
                PendingLog::Footer { command, flags } => {
                    self.logger.footer(command, flags).await;
                }
                PendingLog::Info(msg) => {
                    if let Some(name) = &state.run_scope {
                        self.logger
                            .scope_event("run", name, '|', "info", msg, false)
                            .await;
                    } else {
                        self.logger.info(msg).await;
                    }
                }
                PendingLog::Success(msg) => {
                    if let Some(name) = &state.run_scope {
                        self.logger
                            .scope_event("run", name, '|', "info", msg, false)
                            .await;
                    } else {
                        self.logger.success(msg).await;
                    }
                }
                PendingLog::Error(msg) => {
                    if let Some(name) = &state.run_scope {
                        self.logger
                            .scope_event("run", name, '|', "error", msg, false)
                            .await;
                    } else {
                        self.logger.error(msg).await;
                    }
                }
                PendingLog::Warn(msg) => {
                    if let Some(name) = &state.run_scope {
                        self.logger
                            .scope_event("run", name, '|', "warn", msg, false)
                            .await;
                    } else {
                        self.logger.warn(msg).await;
                    }
                }
                PendingLog::TaskResult {
                    kind,
                    name,
                    marker,
                    status,
                    detail,
                } => {
                    let nested =
                        *kind == "attempt" || (*kind == "task" && state.watch_scope.is_some());
                    self.logger
                        .scope_event(kind, name, *marker, status, detail, nested)
                        .await
                }
                PendingLog::TaskDiagnosticBody { detail, nested } => {
                    self.logger.scope_body(detail, *nested).await;
                }
                PendingLog::TaskDiagnosticHeader {
                    name,
                    status,
                    detail,
                    nested,
                } => {
                    self.logger
                        .diagnostic_header(name, status, detail, *nested)
                        .await;
                }
                PendingLog::TaskDiagnosticNote {
                    name,
                    detail,
                    nested,
                } => {
                    self.logger.diagnostic_note(name, detail, *nested).await;
                }
                PendingLog::TaskOutput(line) => {
                    self.logger
                        .task_output(line, state.watch_scope.is_some())
                        .await
                }
                PendingLog::Interrupt(line) => {
                    self.logger.interrupt_line(line).await;
                }
                PendingLog::BlankLine => {
                    self.logger.blank_line().await;
                }
                PendingLog::DebugContinuation { message, nested } => {
                    self.logger.debug_continuation(message, *nested).await;
                }
                PendingLog::Debug(msg) => {
                    if let Some(name) = &state.run_scope {
                        for detail in msg {
                            self.logger
                                .scope_event("run", name, '|', "info", detail, false)
                                .await;
                        }
                    } else {
                        self.logger.debug(msg).await;
                    }
                }
                PendingLog::Fenced(title, lines, is_error, command) => {
                    if state.run_scope.is_some() {
                        if let Some(command) = command {
                            self.logger
                                .task_output(&command_detail(command), state.watch_scope.is_some())
                                .await;
                        }
                        if !title.starts_with("╭─") {
                            self.logger
                                .task_output(title, state.watch_scope.is_some())
                                .await;
                        }
                        for output in lines {
                            self.logger
                                .task_output(output, state.watch_scope.is_some())
                                .await;
                        }
                        let _ = is_error;
                    } else {
                        self.logger
                            .fenced(title, lines, *is_error, command.as_deref())
                            .await
                    }
                }
                PendingLog::Intro(msg) => self.logger.intro(msg).await,
                PendingLog::Summary(title, items) => self.logger.summary(title, items).await,
                PendingLog::Step(msg) => self.logger.step(msg).await,
                PendingLog::Remark(msg) => self.logger.remark(msg).await,
                PendingLog::Outro(msg) => self.logger.outro(msg).await,
                PendingLog::OutroCancel(msg) => self.logger.outro_cancel(msg).await,
                PendingLog::DaemonStarted {
                    task_name,
                    display_name,
                    startup_duration,
                    status_message,
                } => {
                    self.spin.stop().await;
                    let detail = format!(
                        "elapsed={} status=\"{}\" label=\"{}\"",
                        format_duration(startup_duration.as_secs_f64()),
                        status_message.replace('"', "'"),
                        display_name.replace('"', "'")
                    );
                    self.logger
                        .scope_event(
                            "task",
                            task_name,
                            '~',
                            "ready",
                            &detail,
                            state.watch_scope.is_some(),
                        )
                        .await;
                }
                PendingLog::DaemonStatus {
                    name,
                    status_message,
                } => {
                    self.logger
                        .scope_event(
                            "task",
                            name,
                            '~',
                            "live",
                            &format!("status=\"{}\"", status_message.replace('"', "'")),
                            state.watch_scope.is_some(),
                        )
                        .await;
                }
                PendingLog::DaemonStopped {
                    name,
                    duration,
                    failed,
                    warnings,
                } => {
                    let warnings = if *warnings > 0 {
                        format!(" warnings={warnings}")
                    } else {
                        String::new()
                    };
                    self.logger
                        .scope_event(
                            "task",
                            name,
                            '\\',
                            if *failed { "failed" } else { "stopped" },
                            &format!(
                                "uptime={}{}",
                                format_duration(duration.as_secs_f64()),
                                warnings
                            ),
                            state.watch_scope.is_some(),
                        )
                        .await;
                }
            }
        }

        if popped && !state.verbose && (state.tracker.running_count() > 0 || self.spin.is_running())
        {
            self.spin.unclear();
        }

        if !flushing {
            self.update_spinner_msg(state, false);
        } else {
            self.spin.clear().await;
        }
    }

    fn update_spinner_msg(&mut self, state: &PipelineState, force: bool) {
        if state.finished || state.verbose || state.watch_scope.is_some() {
            return;
        }

        let now = std::time::Instant::now();
        if !force
            && let Some(last_update) = self.last_spinner_update
            && (now.duration_since(last_update).as_millis() as u64) < SPINNER_TEXT_MIN_LIFETIME_MS
        {
            return;
        }

        let count = state.tracker.running_count();
        if count > 0
            && let Some((task_name, latest_task)) = state.tracker.get_latest_running_task_entry()
        {
            let command = latest_task
                .command
                .as_deref()
                .map(|command| {
                    let command = command.strip_prefix("(cmd) ").unwrap_or(command);
                    format!(" $ {command}")
                })
                .unwrap_or_default();
            let msg = format!("[task:{task_name}] started{command}");

            self.spin
                .set_message_with_timer(&msg, latest_task.start_time);
            self.last_spinner_update = Some(now);
        }
    }
}

pub fn build_pipeline_summary_items(
    mode: Mode,
    is_hook: bool,
    targets: &[String],
    elapsed: f64,
    peak_memory_kb: Option<f64>,
) -> Vec<String> {
    let mut items = Vec::new();
    let dim = console::Style::new().color256(COLOR_DIM);
    let bold = console::Style::new().bold();

    if mode == Mode::DryRun {
        // Already printed by UI logic elsewhere for dry-run
    } else if is_hook && targets.is_empty() {
        let time = format_duration(elapsed);
        items.push(format!(
            "{}: {}",
            dim.apply_to("Action"),
            bold.apply_to("Policy verification")
        ));
        items.push(format!(
            "{}: {}",
            dim.apply_to("Duration"),
            bold.apply_to(time)
        ));
    } else {
        let t_label = if targets.len() > 1 {
            "Targets"
        } else {
            "Target"
        };
        let time = format_duration(elapsed);
        items.push(format!(
            "{}: {}",
            dim.apply_to(t_label),
            bold.apply_to(targets.join(", "))
        ));
        items.push(format!(
            "{}: {}",
            dim.apply_to("Duration"),
            bold.apply_to(time)
        ));
    }

    if let Some(mem_kb) = peak_memory_kb
        && matches!(mode, Mode::Debug)
    {
        let mem_val = format!("{:.2} MB", mem_kb / 1024.0);
        items.push(format!(
            "{}: {}",
            dim.apply_to("Peak Memory"),
            bold.apply_to(mem_val)
        ));
    }

    items
}

pub struct PipelineUI {
    state: PipelineState,
    presenter: TerminalPresenter,
    event_queue: VecDeque<UIEvent>,
    last_event_tick: Option<std::time::Instant>,
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;
    use crate::pipeline::event::PipelineLogLevel;
    use async_trait::async_trait;
    use std::sync::Mutex;

    #[derive(Debug)]
    struct RecordingBackend {
        terminal: bool,
        lines: Mutex<Vec<String>>,
        cleared_previous: Mutex<usize>,
    }

    impl RecordingBackend {
        fn new(terminal: bool) -> Self {
            Self {
                terminal,
                lines: Mutex::new(Vec::new()),
                cleared_previous: Mutex::new(0),
            }
        }
    }

    #[async_trait]
    impl OutputBackend for RecordingBackend {
        async fn write_line(&self, text: &str) {
            self.lines.lock().unwrap().push(text.to_string());
        }

        async fn write_str(&self, text: &str) {
            self.lines.lock().unwrap().push(text.to_string());
        }

        async fn clear_line(&self) {}

        async fn clear_previous_lines(&self, lines: usize) {
            *self.cleared_previous.lock().unwrap() += lines;
        }

        fn is_terminal(&self) -> bool {
            self.terminal
        }

        async fn flush(&self) {}
    }

    async fn emit(ui: &mut PipelineUI, event: UIEvent) {
        ui.handle_event(event).await;
        ui.tick(true).await;
    }

    #[tokio::test]
    async fn non_terminal_daemon_emits_a_linear_lifecycle_and_streams_output() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "docs:serve".to_string(),
                description: None,
                command: Some("evin/docs@v1".to_string()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStarted {
                name: "docs:serve".to_string(),
                startup_duration: std::time::Duration::from_millis(1),
                status_message: "Watching documentation changes".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::Log {
                name: "docs:serve".to_string(),
                level: PipelineLogLevel::Info,
                message: "Scanning documentation files...".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStopped {
                name: "docs:serve".to_string(),
                duration: std::time::Duration::from_secs(1),
                failed: false,
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("(task) ↩ docs:serve"))
                .count(),
            0
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("|   Scanning documentation files"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("> [task:docs:serve]") && line.contains("started"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("~ [task:docs:serve]") && line.contains("ready"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\\ [task:docs:serve]") && line.contains("stopped"))
        );
        assert_eq!(*backend.cleared_previous.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn watch_lifecycle_is_nested_inside_the_invocation_scope() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::RunStarted {
                name: "site:preview".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchStarted {
                name: "site:preview".into(),
                paths: vec!["docs/**".into(), "apps/everyinit/src/**".into()],
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "site:build".into(),
                description: None,
                command: Some("npm run build".into()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RawOutput {
                name: "site:build".into(),
                message: "57 pages built".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemFinished {
                name: "site:build".into(),
                failed: false,
                unverified: false,
                cancelled: false,
                duration: std::time::Duration::from_millis(1500),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchAttemptFinished {
                succeeded: true,
                stopped: false,
                duration: std::time::Duration::from_secs(2),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchIdle {
                message: "watching for changes".into(),
                waiting_for_fix: false,
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchStopped {
                succeeded: true,
                reason: "sigint".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RunFinished {
                succeeded: false,
                stopped: true,
                duration: std::time::Duration::from_secs(10),
                detail: "reason=sigint".into(),
            },
        )
        .await;
        let lines = backend.lines.lock().unwrap();
        let index = |needle: &str| lines.iter().position(|line| line.contains(needle)).unwrap();
        assert!(index("> [run:site:preview]") < index("> [watch:site:preview]"));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("paths=docs/**,apps/everyinit/src/**"))
        );
        assert!(index("> [watch:site:preview]") < index("| > [attempt:01]"));
        assert!(index("| > [attempt:01]") < index("| > [task:site:build]"));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("|   |   57 pages built"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\\ [attempt:01]") && line.contains("ok"))
        );
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("~ [watch:site:preview]") && line.contains("live") })
        );
        assert!(index("\\ [watch:site:preview]") < index("\\ [run:site:preview]"));
    }

    #[tokio::test]
    async fn run_diagnostics_use_aligned_scope_rows_with_hints() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, false, backend.clone());
        let source_path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pipeline/ui.rs");
        let source = std::fs::read_to_string(source_path).unwrap();
        let source_offset = source
            .find("run_diagnostics_use_aligned_scope_rows_with_hints")
            .unwrap();
        let source_line = source[..source_offset]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        emit(
            &mut ui,
            UIEvent::RunStarted {
                name: "verify".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "lint".into(),
                description: None,
                command: None,
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::Diagnostic {
                item_name: "lint".into(),
                diagnostic: evin_diagnostic::Diagnostic::new(
                    "Deprecated setting",
                    evin_diagnostic::IssueCode::new("W_701"),
                )
                .with_severity(evin_diagnostic::Severity::Warning)
                .with_hint("rename on.hook to on.hooks")
                .with_file_span(
                    source_path,
                    source_offset,
                    12,
                    Some("diagnostic test".into()),
                ),
                message: "The on.hook setting is deprecated.".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemFinished {
                name: "lint".into(),
                failed: false,
                unverified: false,
                cancelled: false,
                duration: std::time::Duration::from_millis(100),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RunFinished {
                succeeded: true,
                stopped: false,
                duration: std::time::Duration::from_millis(100),
                detail: String::new(),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().any(|line| {
            line.contains("| [task:lint]") && line.contains("warn") && line.contains("code=W_701")
        }));
        assert!(lines.iter().any(|line| {
            line.starts_with("|                       note")
                && !line.contains("[task:lint]")
                && line.contains("hint=rename on.hook to on.hooks")
        }));
        assert!(!lines.iter().any(|line| line.contains("╭─(error)")));
        let diagnostic_rows = lines.join(" ");
        assert!(
            diagnostic_rows.contains(&format!("{source_line} |"))
                && diagnostic_rows.contains("async fn"),
            "diagnostic rows: {lines:?}"
        );
        assert!(lines.iter().any(|line| {
            line.contains("\\ [run:verify]")
                && line.contains("tasks=1/1")
                && line.contains("warnings=1")
        }));
    }

    #[tokio::test]
    async fn verbose_debug_records_and_output_stay_inside_the_task_scope() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Debug, false, true, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::RunStarted {
                name: "build".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "build".into(),
                description: None,
                command: Some("(cmd) cargo build --workspace --locked".into()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RawOutput {
                name: "build".into(),
                message: String::new(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RawOutput {
                name: "build".into(),
                message: "Finished dev profile".into(),
            },
        )
        .await;
        for message in [
            "[E_202] task_id=build in_degree=0",
            "[E_105] target=apps/a/.evin/module.flow name=a tasks=3",
            "[E_105] target=apps/b/.evin/module.flow name=b tasks=4",
            "[E_602] env_vars=5 (default)",
            "[E_603] duration_ms=35 exit_code=0",
        ] {
            emit(
                &mut ui,
                UIEvent::StructuralDebug {
                    name: "build".into(),
                    message: message.into(),
                    snapshot_key: None,
                },
            )
            .await;
        }
        emit(
            &mut ui,
            UIEvent::ItemFinished {
                name: "build".into(),
                failed: false,
                unverified: false,
                cancelled: false,
                duration: std::time::Duration::from_millis(40),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::RunFinished {
                succeeded: true,
                stopped: false,
                duration: std::time::Duration::from_millis(50),
                detail: String::new(),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        let index = |needle: &str| lines.iter().position(|line| line.contains(needle)).unwrap();
        assert!(index("> [task:build]") < index("[E_202]"));
        assert!(index("[E_202]") < index("[E_603]"));
        assert!(index("[E_603]") < index("+ [task:build]"));
        assert!(index("Finished dev profile") < index("+ [task:build]"));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("$ cargo build --workspace"))
        );
        assert!(!lines.iter().any(|line| line.contains("$ (cmd)")));
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("[E_105]") && !line.contains("[task:build]") })
        );
        let module_records = lines
            .iter()
            .filter(|line| line.contains("[E_105]"))
            .collect::<Vec<_>>();
        assert_eq!(module_records.len(), 2);
        assert!(module_records[0].contains("[task:build]"));
        assert!(!module_records[1].contains("[task:build]"));
        assert!(!lines.iter().any(|line| line.trim() == "|"));
    }

    #[tokio::test]
    async fn critical_configuration_diagnostic_closes_the_run_as_critical() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, false, backend.clone());
        emit(
            &mut ui,
            UIEvent::RunStarted {
                name: "verify".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::Diagnostic {
                item_name: "resolve".into(),
                diagnostic: evin_diagnostic::Diagnostic::new(
                    "Dependency cycle",
                    evin_diagnostic::IssueCode::new("issue-cycle-detected"),
                ),
                message: "dependency cycle detected".into(),
            },
        )
        .await;
        emit(&mut ui, UIEvent::PipelineState { success: false }).await;
        emit(
            &mut ui,
            UIEvent::RunFinished {
                succeeded: false,
                stopped: false,
                duration: std::time::Duration::from_millis(12),
                detail: "tasks=0/4".into(),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().any(|line| {
            line.contains("| [task:resolve]")
                && line.contains("critical")
                && line.contains("code=issue-cycle-detected")
        }));
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("\\ [run:verify]") && line.contains("critical") })
        );
    }

    #[tokio::test]
    async fn terminal_daemon_uses_scrollback_rows_without_redrawing_a_panel() {
        let backend = Arc::new(RecordingBackend::new(true));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "docs:serve".to_string(),
                description: Some("Serve live-reloading documentation dev server".to_string()),
                command: Some("evin/docs@v1".to_string()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStarted {
                name: "docs:serve".to_string(),
                startup_duration: std::time::Duration::from_millis(1),
                status_message: "Watching documentation changes".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::Log {
                name: "docs:serve".to_string(),
                level: PipelineLogLevel::Info,
                message: "Scanning documentation files...".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStatus {
                name: "docs:serve".to_string(),
                status_message: "Rebuilding documentation".to_string(),
            },
        )
        .await;

        assert_eq!(*backend.cleared_previous.lock().unwrap(), 0);
        let lines = backend.lines.lock().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("|   Scanning documentation files"))
        );
        assert!(lines.iter().any(|line| {
            let plain = console::strip_ansi_codes(line);
            plain.contains("~ [task:docs:serve]") && plain.contains("ready")
        }));
        assert!(!lines.iter().any(|line| line.contains("╭─")));
    }

    #[tokio::test]
    async fn tty_progress_redraws_the_aligned_task_start_row() {
        let backend = Arc::new(RecordingBackend::new(true));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, false, backend.clone());
        ui.handle_event(UIEvent::ItemStarted {
            name: "build".into(),
            description: None,
            command: Some("cargo build".into()),
        })
        .await;
        ui.tick(false).await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        ui.presenter.spin.stop().await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().any(|line| {
            let plain = console::strip_ansi_codes(line);
            plain.starts_with("> [task:build]")
                && plain.find("started") == Some(24)
                && plain.contains("$ cargo build")
                && plain.contains("elapsed=")
        }));
    }

    #[tokio::test]
    async fn daemon_start_row_keeps_the_builtin_action_command() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "docs:serve".to_string(),
                description: None,
                command: Some("evin/docs@v1".to_string()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStarted {
                name: "docs:serve".to_string(),
                startup_duration: std::time::Duration::from_millis(1),
                status_message: "Watching documentation changes".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::Log {
                name: "docs:serve".to_string(),
                level: PipelineLogLevel::Info,
                message: "Documentation site generated".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStopped {
                name: "docs:serve".to_string(),
                duration: std::time::Duration::from_secs(1),
                failed: false,
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().any(|line| {
            line.contains("> [task:docs:serve]") && line.contains("$ evin/docs@v1")
        }));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("|   Documentation site generated"))
        );
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("\\ [task:docs:serve]") && line.contains("stopped") })
        );
    }

    #[tokio::test]
    async fn watch_changes_use_linear_scopes_and_preserve_history() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());
        emit(
            &mut ui,
            UIEvent::WatchStarted {
                name: "site:preview".to_string(),
                paths: vec!["docs/**".into()],
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "docs:serve".to_string(),
                description: Some("Serve documentation".to_string()),
                command: Some("evin/docs@v1".to_string()),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStarted {
                name: "docs:serve".to_string(),
                startup_duration: std::time::Duration::from_millis(1),
                status_message: "Watching".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "14:34:11  change   crates/evin/src/main.rs".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "14:34:11  restart  source change detected".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::TaskDaemonStopped {
                name: "docs:serve".to_string(),
                duration: std::time::Duration::from_secs(1),
                failed: false,
            },
        )
        .await;

        ui.reset_session().await;
        emit(
            &mut ui,
            UIEvent::Restarting {
                display_name: "Serve documentation".to_string(),
                duration: std::time::Duration::from_millis(1200),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("^ [watch:site:preview]") && line.contains("change"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("> [watch:site:preview]") && line.contains("watching"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\\ [attempt:01]") && line.contains("stopped"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("| > [attempt:02]") && line.contains("started"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\\ [task:docs:serve]") && line.contains("stopped"))
        );
    }

    #[tokio::test]
    async fn structural_debug_bursts_do_not_delay_lifecycle_completion() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Debug, false, true, false, backend.clone());
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "resolve".to_string(),
                description: None,
                command: None,
            },
        )
        .await;

        // Reproduce an active output throttle window. Structural telemetry
        // and the completion must still drain together in the next UI tick.
        ui.last_event_tick = Some(std::time::Instant::now());
        for index in 0..16 {
            ui.handle_event(UIEvent::StructuralDebug {
                name: "resolve".to_string(),
                message: format!("[E_1{index:02}] count={index}"),
                snapshot_key: None,
            })
            .await;
        }
        ui.handle_event(UIEvent::ItemFinished {
            name: "resolve".to_string(),
            failed: false,
            unverified: false,
            cancelled: false,
            duration: std::time::Duration::from_millis(12),
        })
        .await;

        ui.tick(false).await;

        assert!(ui.event_queue.is_empty());
        assert!(!ui.state.tracker.is_running("resolve"));
        let lines = backend.lines.lock().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("[task:resolve]") && line.contains("elapsed=12.0ms") })
        );
    }

    #[tokio::test]
    async fn phase_failure_diagnostic_is_fenced_under_its_phase() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, false, backend.clone());
        emit(
            &mut ui,
            UIEvent::Intro {
                title: "Workspace › Catalog".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemStarted {
                name: "Resolving configuration".into(),
                description: None,
                command: None,
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::PhaseDiagnostic {
                phase_name: "Resolving configuration".into(),
                diagnostic: evin_diagnostic::Diagnostic::new(
                    "Parse Error",
                    evin_diagnostic::IssueCode::custom("issue-yaml-parse-failed"),
                ),
                message: "Parse Error".into(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::ItemFinished {
                name: "Resolving configuration".into(),
                failed: true,
                unverified: false,
                cancelled: false,
                duration: std::time::Duration::from_millis(2),
            },
        )
        .await;
        emit(&mut ui, UIEvent::PipelineState { success: false }).await;
        emit(
            &mut ui,
            UIEvent::OutroCancel {
                message: "Execution failed".into(),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("Workspace › Catalog"))
        );
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("╭─(task) ↩ Resolving configuration"))
                .count(),
            1
        );
        assert!(lines.iter().any(|line| line.contains("Parse Error")));
        assert!(!lines.iter().any(|line| line.contains("╭─(error) ↩")));
        assert!(lines.iter().any(|line| line.contains("Execution failed")));
    }

    #[tokio::test]
    async fn watch_abort_renders_error_step_and_preserves_gutter_to_reload() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());

        emit(
            &mut ui,
            UIEvent::WatchStarted {
                name: "site:preview".to_string(),
                paths: vec!["docs/**".into()],
            },
        )
        .await;

        emit(
            &mut ui,
            UIEvent::Error {
                message: "Execution failed; watching for the next change".to_string(),
            },
        )
        .await;
        emit(&mut ui, UIEvent::PipelineState { success: false }).await;
        emit(
            &mut ui,
            UIEvent::WatchIdle {
                message: "watching for file changes...".to_string(),
                waiting_for_fix: true,
            },
        )
        .await;

        // Watch changes are rendered as structured lifecycle events.
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "19:39:37  change   crates/esh/src/runtime/builtins/flow.rs".to_string(),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "19:39:37  restart  source change detected".to_string(),
            },
        )
        .await;

        ui.reset_session().await;
        emit(
            &mut ui,
            UIEvent::Restarting {
                display_name: "Serve live-reloading documentation dev server".to_string(),
                duration: std::time::Duration::from_millis(5),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        // Error line must be present with error symbol and followed by a connecting gutter bar
        assert!(
            lines
                .iter()
                .any(|line| { line.contains("Execution failed; watching for the next change") })
        );
        // Outro symbol '╰' must NOT be used for intermediate watch failure
        assert!(
            !lines
                .iter()
                .any(|line| { line.contains("╰") && line.contains("Execution aborted") })
        );
        assert!(lines.iter().any(|line| {
            line.contains("^ [watch:site:preview]")
                && line.contains("path=crates/esh/src/runtime/builtins/flow.rs")
        }));
        assert!(!lines.iter().any(|line| line.contains("19:39:37  restart")));
        assert!(
            lines.iter().any(|line| {
                line.contains("~ [watch:site:preview]") && line.contains("waiting")
            })
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("\\ [attempt:01]") && line.contains("stopped"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("| > [attempt:02]") && line.contains("started"))
        );
    }

    #[tokio::test]
    async fn supervisor_cancellation_closes_an_open_failed_watch_session_once() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend.clone());

        emit(
            &mut ui,
            UIEvent::Error {
                message: "Execution failed; watching for the next change".to_string(),
            },
        )
        .await;
        emit(&mut ui, UIEvent::PipelineState { success: false }).await;
        emit(
            &mut ui,
            UIEvent::WatchIdle {
                message: "watching for file changes...".to_string(),
                waiting_for_fix: true,
            },
        )
        .await;

        ui.finalize_cancelled("Execution aborted".to_string()).await;

        let lines = backend.lines.lock().unwrap();
        let closing = lines
            .iter()
            .filter(|line| {
                let plain = console::strip_ansi_codes(line);
                plain.contains('╰') && plain.contains("Execution aborted")
            })
            .count();
        assert_eq!(closing, 1);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("Execution failed; watching for the next change"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn cancellation_finalization_flushes_queued_task_starts() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, true, backend);

        ui.handle_event(UIEvent::ItemStarted {
            name: "test".to_string(),
            description: None,
            command: Some("cargo test".to_string()),
        })
        .await;

        ui.finalize_cancelled("Execution aborted".to_string()).await;

        assert!(ui.is_idle());
        assert_eq!(ui.state.tracker.running_count(), 0);
    }

    #[tokio::test]
    async fn watch_recovery_marks_waiting_and_recovered_with_clean_cycle_breaks() {
        let backend = Arc::new(RecordingBackend::new(false));
        let mut ui = PipelineUI::with_backend(Mode::Normal, false, false, false, backend.clone());

        emit(
            &mut ui,
            UIEvent::WatchStarted {
                name: "site:preview".into(),
                paths: vec!["docs/**".into()],
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchAttemptFinished {
                succeeded: false,
                stopped: false,
                duration: std::time::Duration::from_millis(900),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchIdle {
                message: "watching".into(),
                waiting_for_fix: true,
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "14:00:00  change   docs/guide/intro.md".into(),
            },
        )
        .await;
        ui.reset_session().await;
        emit(
            &mut ui,
            UIEvent::Restarting {
                display_name: "site:preview".into(),
                duration: std::time::Duration::from_millis(50),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchAttemptFinished {
                succeeded: true,
                stopped: false,
                duration: std::time::Duration::from_secs(2),
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchIdle {
                message: "watching".into(),
                waiting_for_fix: false,
            },
        )
        .await;
        emit(
            &mut ui,
            UIEvent::WatchEvent {
                line: "^C interrupt received · shutting down server".into(),
            },
        )
        .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().any(|line| {
            line.contains("~ [watch:site:preview]")
                && line.contains("waiting")
                && line.contains("status=awaiting_fix")
        }));
        let change_idx = lines
            .iter()
            .position(|line| line.contains("^ [watch:site:preview]"))
            .unwrap();
        assert_eq!(lines[change_idx - 1], "");
        assert!(lines.iter().any(|line| {
            line.contains("~ [watch:site:preview]")
                && line.contains("live")
                && line.contains("attempt=02")
                && line.contains("recovered=true")
        }));
        assert!(
            lines
                .iter()
                .any(|line| line == "^C interrupt received · shutting down server")
        );
    }
}

impl PipelineUI {
    pub fn new(mode: Mode, silent_success: bool, debug_enabled: bool, verbose: bool) -> Self {
        Self::with_backend(
            mode,
            silent_success,
            debug_enabled,
            verbose,
            Arc::new(StderrBackend),
        )
    }

    pub fn with_backend(
        mode: Mode,
        silent_success: bool,
        debug_enabled: bool,
        verbose: bool,
        backend: Arc<dyn OutputBackend>,
    ) -> Self {
        Self {
            state: PipelineState::new(mode, silent_success, debug_enabled, verbose),
            presenter: TerminalPresenter::new(backend),
            event_queue: VecDeque::new(),
            last_event_tick: None,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.event_queue.is_empty()
            && self.state.pending_output.is_empty()
            && (self.state.finished || self.state.tracker.running_count() == 0)
    }

    pub async fn reset_session(&mut self) {
        // A cleared spinner is still an active animation task. Stop it before
        // the next watch session starts so redraw loops cannot accumulate.
        self.presenter.spin.stop().await;
        let watch_scope = self.state.watch_scope.clone();
        let watch_attempt = self.state.watch_attempt;
        let watch_attempt_open = self.state.watch_attempt_open;
        let watch_previous_failed = self.state.watch_previous_failed;
        let run_scope = self.state.run_scope.clone();
        let task_count = self.state.task_count;
        let task_success_count = self.state.task_success_count;
        let task_failure_count = self.state.task_failure_count;
        let task_stopped_count = self.state.task_stopped_count;
        let task_skipped_count = self.state.task_skipped_count;
        let warning_total = self.state.warning_total;
        self.state = PipelineState::new(
            self.state.mode,
            self.state.silent_success,
            self.state.debug_enabled,
            self.state.verbose,
        );
        self.state.watch_scope = watch_scope;
        self.state.watch_attempt = watch_attempt;
        self.state.watch_attempt_open = watch_attempt_open;
        self.state.watch_previous_failed = watch_previous_failed;
        self.state.run_scope = run_scope;
        self.state.task_count = task_count;
        self.state.task_success_count = task_success_count;
        self.state.task_failure_count = task_failure_count;
        self.state.task_stopped_count = task_stopped_count;
        self.state.task_skipped_count = task_skipped_count;
        self.state.warning_total = warning_total;
        self.event_queue.clear();
        self.last_event_tick = None;
    }

    /// Finalize the complete invocation after supervisor cancellation. This is
    /// deliberately distinct from an intermediate failed watch session, which
    /// keeps its gutter open while waiting for another change.
    pub async fn finalize_cancelled(&mut self, message: String) {
        // A cancellation may arrive before the next UI tick has applied a
        // queued ItemStarted event. Apply queued lifecycle events first so a
        // stale start cannot reopen a task after PipelineState clears it.
        self.tick(true).await;

        let daemons: Vec<_> = self.state.daemons.iter().cloned().collect();
        for name in daemons {
            let duration = self
                .state
                .tracker
                .get(&name)
                .map(|task| task.start_time.elapsed())
                .unwrap_or_default();
            self.state.ingest(UIEvent::TaskDaemonStopped {
                name,
                duration,
                failed: false,
            });
        }
        self.state.ingest(UIEvent::PipelineState { success: false });
        self.presenter.tick(&mut self.state, true).await;
        self.presenter.spin.stop().await;
        self.state.ingest(UIEvent::OutroCancel { message });
        self.presenter.tick(&mut self.state, true).await;
    }

    pub async fn handle_event(&mut self, event: UIEvent) -> bool {
        let is_running = match &event {
            UIEvent::Diagnostic { item_name, .. } => self.state.tracker.is_running(item_name),
            UIEvent::PhaseDiagnostic { phase_name, .. } => {
                self.state.tracker.is_running(phase_name)
            }
            _ => true,
        };

        self.event_queue.push_back(event);
        !is_running
    }

    pub async fn tick(&mut self, flushing: bool) {
        let now = std::time::Instant::now();

        let newly_live = self
            .state
            .tracker
            .running_tasks
            .iter()
            .filter_map(|name| {
                self.state.tracker.get(name).and_then(|task| {
                    (task.service
                        && !task.live_shown
                        && now.duration_since(task.start_time).as_secs() >= 5)
                        .then(|| name.clone())
                })
            })
            .collect::<Vec<_>>();
        for name in newly_live {
            if let Some(task) = self.state.tracker.get_mut(&name) {
                task.live_shown = true;
            }
            self.state.ingest(UIEvent::TaskLive { name });
        }

        if flushing {
            while let Some(event) = self.event_queue.pop_front() {
                self.state.ingest(event.clone());
                self.presenter
                    .handle_immediate_events(&self.state, &event)
                    .await;
            }
        } else {
            while let Some(event) = self.event_queue.front() {
                let is_fast = matches!(
                    event,
                    UIEvent::PipelineStart { .. }
                        | UIEvent::PipelineState { .. }
                        | UIEvent::ItemStarted { .. }
                        | UIEvent::ItemFinished { .. }
                        | UIEvent::Intro { .. }
                        | UIEvent::Log { .. }
                        | UIEvent::Activity { .. }
                        | UIEvent::RawOutput { .. }
                        // A task can publish many structural records at once.
                        // They aggregate into one final block and must never
                        // hold a lifecycle completion behind output pacing.
                        | UIEvent::StructuralDebug { .. }
                        | UIEvent::Progress { .. }
                        | UIEvent::TaskDaemonStarted { .. }
                        | UIEvent::TaskDaemonStatus { .. }
                        | UIEvent::TaskDaemonStopped { .. }
                        | UIEvent::Error { .. }
                        | UIEvent::WatchIdle { .. }
                );

                let can_process = if let Some(last) = self.last_event_tick {
                    is_fast || now.duration_since(last).as_millis() as u64 >= UI_OUTPUT_MIN_DELAY_MS
                } else {
                    true
                };

                if can_process {
                    let event = self.event_queue.pop_front().unwrap();
                    self.state.ingest(event.clone());
                    self.presenter
                        .handle_immediate_events(&self.state, &event)
                        .await;
                    if !is_fast {
                        self.last_event_tick = Some(now);
                    }
                } else {
                    break;
                }
            }
        }

        self.presenter.tick(&mut self.state, flushing).await;
    }
}
