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

use super::event::{PipelineLogLevel, UIEvent};
use crate::render::{
    Mode, SYMBOL_FENCED_ERROR_PREFIX, SYMBOL_FENCED_TASK_PREFIX, command_detail, format_duration,
};

use std::collections::{BTreeSet, HashMap, VecDeque};

// --- Pending Output Types ---
pub enum PendingLog {
    Header {
        version: String,
        mode: String,
        os: String,
        arch: String,
        shell: String,
    },
    WorkspaceHeader {
        version: String,
        workspace: String,
    },
    Footer {
        command: String,
        flags: Vec<String>,
    },
    Info(String),
    Success(String),
    Error(String),
    Warn(String),
    TaskResult {
        kind: String,
        name: String,
        marker: char,
        status: String,
        detail: String,
    },
    TaskDiagnosticBody {
        detail: String,
        nested: bool,
    },
    TaskDiagnosticHeader {
        name: String,
        status: String,
        detail: String,
        nested: bool,
    },
    TaskDiagnosticNote {
        name: String,
        detail: String,
        nested: bool,
    },
    TaskOutput(String),
    Interrupt(String),
    BlankLine,
    DebugContinuation {
        message: String,
        nested: bool,
    },
    Debug(Vec<String>),
    Fenced(String, Vec<String>, bool, Option<String>),
    Intro(String),
    Summary(String, Vec<String>),
    Step(String),
    Remark(String),
    Outro(String),
    OutroCancel(String),
    DaemonStarted {
        task_name: String,
        display_name: String,
        startup_duration: std::time::Duration,
        status_message: String,
    },
    DaemonStatus {
        name: String,
        status_message: String,
    },
    DaemonStopped {
        name: String,
        duration: std::time::Duration,
        failed: bool,
        warnings: usize,
    },
}

pub struct RenderedLine {
    pub log: PendingLog,
    pub enqueued_at: std::time::Instant,
}

#[derive(Debug, Clone)]
pub struct TaskStepOutput {
    pub step_number: usize,
    pub step_count: usize,
    pub footer: Option<String>,
    pub lines: Vec<String>,
    pub debug_lines: Vec<String>,
    pub debug_snapshot_indexes: HashMap<String, usize>,
    pub has_error: bool,
}

// --- Task Tracker & State ---
pub struct TaskState {
    pub display_name: String,
    pub command: Option<String>,
    pub start_time: std::time::Instant,
    pub buffer: Vec<String>,
    /// Warning and error activity that must remain visible without --verbose.
    pub important_activity: Vec<String>,
    pub activity_had_error: bool,
    pub warning_count: usize,
    /// Complete output produced after the task transitions into a daemon.
    /// The presenter renders a short tail live and the UI keeps this complete
    /// transcript for the final, non-interactive-safe fence.
    pub daemon_output: Vec<String>,
    pub daemon_had_error: bool,
    pub debug_buffer: Vec<String>,
    pub debug_snapshot_indexes: HashMap<String, usize>,
    pub fenced_buffer: Vec<(String, Vec<String>, bool, Option<String>)>,
    pub step_outputs: Vec<TaskStepOutput>,
    pub active_step: Option<usize>,
    pub diagnosed: bool,
    pub was_parallel: bool,
    pub is_daemon: bool,
    pub service: bool,
    pub live_shown: bool,
    pub expanded: bool,
}

impl TaskState {
    pub fn new(display_name: String, command: Option<String>) -> Self {
        Self {
            display_name,
            command,
            start_time: std::time::Instant::now(),
            buffer: Vec::new(),
            important_activity: Vec::new(),
            activity_had_error: false,
            warning_count: 0,
            daemon_output: Vec::new(),
            daemon_had_error: false,
            debug_buffer: Vec::new(),
            debug_snapshot_indexes: HashMap::new(),
            fenced_buffer: Vec::new(),
            step_outputs: Vec::new(),
            active_step: None,
            diagnosed: false,
            was_parallel: false,
            is_daemon: false,
            service: false,
            live_shown: false,
            expanded: false,
        }
    }
}

#[derive(Default)]
pub struct TaskTracker {
    pub tasks: HashMap<String, TaskState>,
    pub running_tasks: BTreeSet<String>,
}

impl TaskTracker {
    pub fn new() -> Self {
        Self {
            tasks: HashMap::new(),
            running_tasks: BTreeSet::new(),
        }
    }

    pub fn add(
        &mut self,
        name: String,
        display_name: String,
        command: Option<String>,
        expanded: bool,
    ) {
        let mut state = TaskState::new(display_name, command);
        state.expanded = expanded;
        if let Some(existing) = self.tasks.get(&name) {
            state.buffer = existing.buffer.clone();
            state.important_activity = existing.important_activity.clone();
            state.activity_had_error = existing.activity_had_error;
            state.warning_count = existing.warning_count;
            state.daemon_output = existing.daemon_output.clone();
            state.daemon_had_error = existing.daemon_had_error;
            state.debug_buffer = existing.debug_buffer.clone();
            state.debug_snapshot_indexes = existing.debug_snapshot_indexes.clone();
            state.diagnosed = existing.diagnosed;
            state.was_parallel = existing.was_parallel;
        }

        if !self.running_tasks.is_empty() {
            state.was_parallel = true;
            for r in &self.running_tasks {
                if let Some(t) = self.tasks.get_mut(r) {
                    t.was_parallel = true;
                }
            }
        }
        self.tasks.insert(name.clone(), state);
        self.running_tasks.insert(name);
    }

    pub fn remove(&mut self, name: &str) -> Option<TaskState> {
        self.running_tasks.remove(name);
        self.tasks.remove(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut TaskState> {
        self.tasks.get_mut(name)
    }

    pub fn get(&self, name: &str) -> Option<&TaskState> {
        self.tasks.get(name)
    }

    pub fn is_running(&self, name: &str) -> bool {
        self.running_tasks.contains(name)
    }

    pub fn mark_diagnosed(&mut self, name: &str) {
        if let Some(task) = self.get_mut(name) {
            task.diagnosed = true;
        } else {
            let mut state = TaskState::new(name.to_string(), None);
            state.diagnosed = true;
            self.tasks.insert(name.to_string(), state);
        }
    }

    pub fn get_latest_running_task(&self) -> Option<&TaskState> {
        self.get_latest_running_task_entry().map(|(_, task)| task)
    }

    pub fn get_latest_running_task_entry(&self) -> Option<(&str, &TaskState)> {
        let mut latest_task = None;
        for name in &self.running_tasks {
            if let Some(task) = self.get(name) {
                match latest_task {
                    None => latest_task = Some((name.as_str(), task)),
                    Some((_, latest)) => {
                        if task.start_time > latest.start_time {
                            latest_task = Some((name.as_str(), task));
                        }
                    }
                }
            }
        }
        latest_task
    }

    pub fn get_latest_running_task_mut(&mut self) -> Option<&mut TaskState> {
        let mut latest_name: Option<String> = None;
        let mut latest_time: Option<std::time::Instant> = None;

        for name in &self.running_tasks {
            if let Some(task) = self.tasks.get(name)
                && (latest_time.is_none() || task.start_time > latest_time.unwrap())
            {
                latest_time = Some(task.start_time);
                latest_name = Some(name.clone());
            }
        }

        if let Some(name) = latest_name {
            self.tasks.get_mut(&name)
        } else {
            None
        }
    }

    pub fn running_count(&self) -> usize {
        self.running_tasks.len()
    }
}

fn task_result_detail(
    duration: std::time::Duration,
    was_parallel: bool,
    warnings: usize,
) -> String {
    let mut detail = format!("elapsed={}", format_duration(duration.as_secs_f64()));
    if was_parallel {
        detail.push_str(" parallel=true");
    }
    if warnings > 0 {
        detail.push_str(&format!(" warnings={warnings}"));
    }
    detail
}

fn is_task_setup_debug(message: &str) -> bool {
    ["[E_202]", "[E_110]", "[E_602]"]
        .iter()
        .any(|prefix| message.starts_with(prefix))
}

fn is_timestamped_event(message: &str) -> bool {
    let bytes = message.as_bytes();
    bytes.len() >= 10
        && bytes[2] == b':'
        && bytes[5] == b':'
        && bytes[8] == b' '
        && bytes[9] == b' '
        && [0, 1, 3, 4, 6, 7]
            .into_iter()
            .all(|index| bytes[index].is_ascii_digit())
}

fn diagnostic_severity_label(diagnostic: &evin_diagnostic::Diagnostic) -> &'static str {
    if diagnostic.code.key == "issue-cycle-detected" {
        return "critical";
    }
    match diagnostic.severity {
        evin_diagnostic::Severity::Error => "error",
        evin_diagnostic::Severity::Warning => "warn",
        evin_diagnostic::Severity::Info => "info",
    }
}

fn diagnostic_location(diagnostic: &evin_diagnostic::Diagnostic) -> Option<String> {
    match diagnostic.location.as_ref()? {
        evin_diagnostic::FileLocation::Path { path, line, column } => {
            let mut value = path.clone();
            if let Some(line) = line {
                value.push_str(&format!(":{line}"));
                if let Some(column) = column {
                    value.push_str(&format!(":{column}"));
                }
            }
            Some(value)
        }
        evin_diagnostic::FileLocation::ByteSpan { path, offset, .. } => {
            let Ok(source) = std::fs::read_to_string(path) else {
                return Some(path.clone());
            };
            let offset = (*offset).min(source.len());
            let offset = (0..=offset)
                .rev()
                .find(|index| source.is_char_boundary(*index))
                .unwrap_or(0);
            let preceding = &source[..offset];
            let line = preceding.bytes().filter(|byte| *byte == b'\n').count() + 1;
            let column = preceding
                .rsplit_once('\n')
                .map_or(preceding, |(_, last_line)| last_line)
                .chars()
                .count()
                + 1;
            Some(format!("{path}:{line}:{column}"))
        }
    }
}

fn diagnostic_source_context(diagnostic: &evin_diagnostic::Diagnostic) -> Vec<String> {
    let Some(location) = diagnostic.location.as_ref() else {
        return Vec::new();
    };
    let (path, line) = match location {
        evin_diagnostic::FileLocation::Path { path, line, .. } => {
            (path.as_str(), line.unwrap_or(1))
        }
        evin_diagnostic::FileLocation::ByteSpan { path, offset, .. } => {
            let Ok(source) = std::fs::read_to_string(path) else {
                return Vec::new();
            };
            let offset = (*offset).min(source.len());
            let offset = (0..=offset)
                .rev()
                .find(|index| source.is_char_boundary(*index))
                .unwrap_or(0);
            let line = source[..offset]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1;
            let Some(source_line) = source.lines().nth(line - 1) else {
                return Vec::new();
            };
            return vec![format!("{line} | {source_line}")];
        }
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|source| {
            source
                .lines()
                .nth(line.saturating_sub(1))
                .map(str::to_owned)
        })
        .map(|source_line| vec![format!("{line} | {source_line}")])
        .unwrap_or_default()
}

fn unknown_field_parts(message: &str) -> Option<(String, Vec<String>, String)> {
    let lower = message.to_ascii_lowercase();
    let start = lower.find("unknown field `")? + "unknown field `".len();
    let field_end = message[start..].find('`')? + start;
    let field = message[start..field_end].to_string();
    let tail_start = message[field_end + 1..]
        .find("expected")
        .map(|index| field_end + 1 + index)
        .or_else(|| {
            lower[field_end + 1..]
                .find("allowed fields:")
                .map(|index| field_end + 1 + index)
        });
    let tail = tail_start
        .map(|index| {
            message[index..]
                .trim()
                .trim_start_matches([',', '.'])
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let candidates = backtick_values(&tail);
    Some((field, candidates, tail))
}

fn backtick_values(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('`') else {
            break;
        };
        values.push(rest[..end].to_string());
        rest = &rest[end + 1..];
    }
    values
}

fn suggested_schema_key<'a>(field: &str, candidates: &'a [String]) -> Option<&'a str> {
    candidates
        .iter()
        .map(String::as_str)
        .filter(|candidate| *candidate != field)
        .map(|candidate| (candidate, strsim::normalized_levenshtein(field, candidate)))
        .filter(|(_, score)| *score >= 0.65)
        .max_by(|(left_key, left_score), (right_key, right_score)| {
            left_score
                .total_cmp(right_score)
                .then_with(|| right_key.cmp(left_key))
        })
        .map(|(candidate, _)| candidate)
}

fn enqueue_diagnostic(
    state: &mut PipelineState,
    task_name: &str,
    diagnostic: &evin_diagnostic::Diagnostic,
    message: &str,
) {
    let severity = diagnostic_severity_label(diagnostic);
    if severity == "critical" {
        state.run_critical = true;
    }
    if severity == "error" || severity == "critical" {
        state
            .run_failure_code
            .get_or_insert_with(|| diagnostic.code.key.to_string());
    }
    if severity == "warn"
        && let Some(task) = state.tracker.get_mut(task_name)
    {
        task.warning_count += 1;
    }
    if severity == "warn" {
        state.warning_total += 1;
    }
    let location = diagnostic_location(diagnostic)
        .map(|location| format!(" location={location}"))
        .unwrap_or_default();
    if severity != "error" && severity != "critical" {
        let mut lines = message.lines().filter(|line| !line.trim().is_empty());
        let summary = lines.next().unwrap_or_default().trim();
        state.enqueue(PendingLog::TaskResult {
            kind: "task".to_string(),
            name: task_name.to_string(),
            marker: '|',
            status: severity.to_string(),
            detail: format!("code={}{} {}", diagnostic.code.key, location, summary),
        });
        for line in lines {
            state.enqueue(PendingLog::TaskDiagnosticNote {
                name: task_name.to_string(),
                detail: line.trim().to_string(),
                nested: state.watch_scope.is_some(),
            });
        }
        if let Some(hint) = &diagnostic.hint {
            state.enqueue(PendingLog::TaskDiagnosticNote {
                name: task_name.to_string(),
                detail: format!("hint={hint}"),
                nested: state.watch_scope.is_some(),
            });
        }
        for context in diagnostic_source_context(diagnostic) {
            state.enqueue(PendingLog::TaskDiagnosticNote {
                name: task_name.to_string(),
                detail: context,
                nested: state.watch_scope.is_some(),
            });
        }
        return;
    }
    let mut body = Vec::new();
    let mut suggestion = None;
    if let Some((field, candidates, expected)) = unknown_field_parts(message) {
        body.push(format!("unknown field `{field}`"));
        suggestion = suggested_schema_key(&field, &candidates)
            .map(|suggestion| format!("did you mean `{suggestion}`?"));
        if state.verbose && !expected.is_empty() {
            body.push(expected);
        }
    } else {
        body.extend(
            message
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| line.trim().to_string()),
        );
    }
    state.enqueue(PendingLog::TaskDiagnosticHeader {
        name: task_name.to_string(),
        status: severity.to_string(),
        detail: format!("code={}{}", diagnostic.code.key, location),
        nested: state.watch_scope.is_some(),
    });
    for line in body {
        state.enqueue(PendingLog::TaskDiagnosticBody {
            detail: line,
            nested: state.watch_scope.is_some(),
        });
    }
    if let Some(suggestion) = suggestion {
        state.enqueue(PendingLog::TaskDiagnosticNote {
            name: task_name.to_string(),
            detail: suggestion,
            nested: state.watch_scope.is_some(),
        });
    }
    if let Some(hint) = &diagnostic.hint {
        state.enqueue(PendingLog::TaskDiagnosticNote {
            name: task_name.to_string(),
            detail: format!("hint={hint}"),
            nested: state.watch_scope.is_some(),
        });
    }
    for context in diagnostic_source_context(diagnostic) {
        state.enqueue(PendingLog::TaskDiagnosticNote {
            name: task_name.to_string(),
            detail: context,
            nested: state.watch_scope.is_some(),
        });
    }
}

fn enqueue_runtime_level(
    state: &mut PipelineState,
    name: &str,
    level: PipelineLogLevel,
    message: String,
) {
    let status = match level {
        PipelineLogLevel::Debug | PipelineLogLevel::Info => "info",
        PipelineLogLevel::Warn => "warn",
        PipelineLogLevel::Error => "error",
    };
    if status == "warn" {
        state.warning_total += 1;
    }
    state.enqueue(PendingLog::TaskResult {
        kind: "task".to_string(),
        name: name.to_string(),
        marker: '|',
        status: status.to_string(),
        detail: message,
    });
}

// --- Pipeline State Machine ---
pub struct PipelineState {
    pub mode: Mode,
    pub silent_success: bool,
    pub debug_enabled: bool,
    pub tracker: TaskTracker,
    pub daemons: BTreeSet<String>,
    pub pending_output: VecDeque<RenderedLine>,
    pub pipeline_start_time: std::time::Instant,
    pub global_progress: Option<String>,
    pub finished: bool,
    pub success: Option<bool>,
    pub verbose: bool,
    pub watch_scope: Option<String>,
    pub watch_attempt: u64,
    pub watch_attempt_open: bool,
    pub watch_previous_failed: bool,
    pub run_scope: Option<String>,
    pub run_critical: bool,
    pub run_failure_code: Option<String>,
    pub task_count: usize,
    pub task_success_count: usize,
    pub task_failure_count: usize,
    pub task_stopped_count: usize,
    pub task_skipped_count: usize,
    pub warning_total: usize,
}

impl PipelineState {
    pub fn new(mode: Mode, silent_success: bool, debug_enabled: bool, verbose: bool) -> Self {
        Self {
            mode,
            silent_success,
            debug_enabled,
            tracker: TaskTracker::new(),
            daemons: BTreeSet::new(),
            pending_output: VecDeque::new(),
            pipeline_start_time: std::time::Instant::now(),
            global_progress: None,
            finished: false,
            success: None,
            verbose,
            watch_scope: None,
            watch_attempt: 0,
            watch_attempt_open: false,
            watch_previous_failed: false,
            run_scope: None,
            run_critical: false,
            run_failure_code: None,
            task_count: 0,
            task_success_count: 0,
            task_failure_count: 0,
            task_stopped_count: 0,
            task_skipped_count: 0,
            warning_total: 0,
        }
    }

    fn enqueue(&mut self, log: PendingLog) {
        self.pending_output.push_back(RenderedLine {
            log,
            enqueued_at: std::time::Instant::now(),
        });
    }

    fn enqueue_debug_lines(&mut self, task_name: &str, lines: Vec<String>) {
        if self.run_scope.is_some() {
            let mut in_module_burst = false;
            for detail in lines {
                let module_record = detail.starts_with("[E_105]");
                if module_record && in_module_burst {
                    self.enqueue(PendingLog::DebugContinuation {
                        message: detail,
                        nested: self.watch_scope.is_some(),
                    });
                } else {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: task_name.to_string(),
                        marker: '|',
                        status: "info".to_string(),
                        detail,
                    });
                }
                in_module_burst = module_record;
            }
        } else {
            self.enqueue(PendingLog::Debug(lines));
        }
    }

    fn take_task_setup_debug(task: &mut TaskState) -> Vec<String> {
        let mut snapshot_keys = HashMap::<usize, Vec<String>>::new();
        for (key, index) in std::mem::take(&mut task.debug_snapshot_indexes) {
            snapshot_keys.entry(index).or_default().push(key);
        }

        let mut setup = Vec::new();
        let mut retained = Vec::new();
        let mut retained_indexes = HashMap::new();
        for (index, line) in std::mem::take(&mut task.debug_buffer)
            .into_iter()
            .enumerate()
        {
            if is_task_setup_debug(&line) {
                setup.push(line);
            } else {
                let new_index = retained.len();
                retained.push(line);
                if let Some(keys) = snapshot_keys.remove(&index) {
                    for key in keys {
                        retained_indexes.insert(key, new_index);
                    }
                }
            }
        }
        task.debug_buffer = retained;
        task.debug_snapshot_indexes = retained_indexes;
        setup
    }

    fn flush_phase_debug_before_diagnostic(&mut self, phase_name: &str) {
        let Some(task) = self.tracker.get_mut(phase_name) else {
            return;
        };
        let mut before = Vec::new();
        let mut after = Vec::new();
        for line in std::mem::take(&mut task.debug_buffer) {
            if line.starts_with("[E_501]") {
                after.push(line);
            } else {
                before.push(line);
            }
        }
        task.debug_buffer = after;
        if !before.is_empty() {
            self.enqueue_debug_lines(phase_name, before);
        }
    }

    pub fn ingest(&mut self, event: UIEvent) {
        match event {
            UIEvent::PipelineStart { message } => {
                self.global_progress = Some(message);
            }
            UIEvent::RunStarted { name } => {
                self.run_scope = Some(name.clone());
                self.enqueue(PendingLog::TaskResult {
                    kind: "run".to_string(),
                    name,
                    marker: '>',
                    status: "started".to_string(),
                    detail: String::new(),
                });
            }
            UIEvent::RunFinished {
                succeeded,
                stopped,
                duration,
                detail,
            } => {
                if let Some(name) = &self.run_scope {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "run".to_string(),
                        name: name.clone(),
                        marker: '\\',
                        status: if stopped {
                            "stopped"
                        } else if self.run_critical {
                            "critical"
                        } else if succeeded {
                            "ok"
                        } else {
                            "failed"
                        }
                        .to_string(),
                        detail: {
                            let mut summary = if !succeeded && !stopped && detail == "reason=failed"
                            {
                                self.run_failure_code
                                    .as_ref()
                                    .map(|code| format!("code={code}"))
                                    .unwrap_or_else(|| "code=task-failed".to_string())
                            } else {
                                detail
                            };
                            if self.task_count > 0 {
                                summary.push_str(&format!(
                                    " tasks={}/{}",
                                    self.task_success_count, self.task_count
                                ));
                            }
                            if self.task_failure_count > 0 {
                                summary.push_str(&format!(" failed={}", self.task_failure_count));
                            }
                            if self.task_stopped_count > 0 {
                                summary.push_str(&format!(" stopped={}", self.task_stopped_count));
                            }
                            if self.task_skipped_count > 0 {
                                summary.push_str(&format!(" skipped={}", self.task_skipped_count));
                            }
                            if self.warning_total > 0 {
                                summary.push_str(&format!(" warnings={}", self.warning_total));
                            }
                            if !summary.is_empty() {
                                summary.push(' ');
                            }
                            summary.push_str(&format!(
                                "elapsed={}",
                                format_duration(duration.as_secs_f64())
                            ));
                            summary
                        },
                    });
                }
            }
            UIEvent::Restarting {
                display_name,
                duration,
            } => {
                let watch_name = self
                    .watch_scope
                    .clone()
                    .unwrap_or_else(|| display_name.clone());
                if self.watch_attempt_open {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "attempt".to_string(),
                        name: format!("{:02}", self.watch_attempt),
                        marker: '\\',
                        status: "stopped".to_string(),
                        detail: "reason=refresh".to_string(),
                    });
                }
                self.watch_attempt += 1;
                self.watch_attempt_open = true;
                self.enqueue(PendingLog::TaskResult {
                    kind: "attempt".to_string(),
                    name: format!("{:02}", self.watch_attempt),
                    marker: '>',
                    status: "started".to_string(),
                    detail: format!("reload_elapsed={}", format_duration(duration.as_secs_f64())),
                });
                self.watch_scope.get_or_insert(watch_name);
            }
            UIEvent::WatchStarted { name, paths } => {
                self.watch_scope = Some(name.clone());
                self.watch_attempt = 1;
                self.watch_attempt_open = true;
                self.enqueue(PendingLog::TaskResult {
                    kind: "watch".to_string(),
                    name,
                    marker: '>',
                    status: "watching".to_string(),
                    detail: if paths.is_empty() {
                        String::new()
                    } else {
                        format!("paths={}", paths.join(","))
                    },
                });
                self.enqueue(PendingLog::TaskResult {
                    kind: "attempt".to_string(),
                    name: "01".to_string(),
                    marker: '>',
                    status: "started".to_string(),
                    detail: String::new(),
                });
            }
            UIEvent::WatchAttemptFinished {
                succeeded,
                stopped,
                duration,
            } => {
                if self.watch_attempt_open {
                    if !stopped && !succeeded {
                        self.watch_previous_failed = true;
                    }
                    self.enqueue(PendingLog::TaskResult {
                        kind: "attempt".to_string(),
                        name: format!("{:02}", self.watch_attempt),
                        marker: '\\',
                        status: if stopped {
                            "stopped"
                        } else if succeeded {
                            "ok"
                        } else {
                            "failed"
                        }
                        .to_string(),
                        detail: format!("elapsed={}", format_duration(duration.as_secs_f64())),
                    });
                    self.watch_attempt_open = false;
                }
            }
            UIEvent::WatchStopped { succeeded, reason } => {
                if let Some(name) = &self.watch_scope {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "watch".to_string(),
                        name: name.clone(),
                        marker: '\\',
                        status: if succeeded || reason == "sigint" {
                            "stopped"
                        } else {
                            "failed"
                        }
                        .to_string(),
                        detail: format!("reason={reason}"),
                    });
                }
                self.watch_scope = None;
            }
            UIEvent::WatchEvent { line } => {
                if let Some((_, changed)) = line.split_once("  change   ") {
                    let name = self
                        .watch_scope
                        .clone()
                        .or_else(|| self.daemons.iter().next().cloned())
                        .or_else(|| self.tracker.running_tasks.iter().next().cloned())
                        .unwrap_or_else(|| "run".to_string());
                    let detail = if let Some((count, path)) = changed.split_once(" files in ") {
                        format!("files={count} path={path}")
                    } else {
                        format!("path={changed}")
                    };
                    self.enqueue(PendingLog::BlankLine);
                    self.enqueue(PendingLog::TaskResult {
                        kind: "watch".to_string(),
                        name,
                        marker: '^',
                        status: "change".to_string(),
                        detail,
                    });
                } else if line.starts_with("^C ") {
                    self.enqueue(PendingLog::Interrupt(line));
                } else if let Some(name) = self.daemons.iter().next()
                    && let Some(task) = self.tracker.get_mut(name)
                {
                    task.daemon_output.push(line.clone());
                }
            }
            UIEvent::WatchIdle {
                waiting_for_fix, ..
            } => {
                if let Some(name) = &self.watch_scope {
                    let (status, detail) = if waiting_for_fix {
                        self.watch_previous_failed = true;
                        (
                            "waiting",
                            format!("attempt={:02} status=awaiting_fix", self.watch_attempt),
                        )
                    } else if self.watch_previous_failed {
                        self.watch_previous_failed = false;
                        (
                            "live",
                            format!("attempt={:02} recovered=true", self.watch_attempt),
                        )
                    } else {
                        ("live", format!("attempt={:02}", self.watch_attempt))
                    };
                    self.enqueue(PendingLog::TaskResult {
                        kind: "watch".to_string(),
                        name: name.clone(),
                        marker: '~',
                        status: status.to_string(),
                        detail,
                    });
                }
            }
            UIEvent::ItemStarted {
                name,
                description,
                command,
            } => {
                self.task_count += 1;
                let display_name = description.unwrap_or_else(|| name.clone());
                let expanded = self.verbose;
                self.tracker
                    .add(name.clone(), display_name, command.clone(), expanded);
                if expanded {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: '>',
                        status: "started".to_string(),
                        detail: command
                            .map(|command| {
                                if self.run_scope.is_some() {
                                    command_detail(&command)
                                } else {
                                    format!("$ {command}")
                                }
                            })
                            .unwrap_or_default(),
                    });
                }
                if self.debug_enabled && self.run_scope.is_some() {
                    let setup_debug = self
                        .tracker
                        .get_mut(&name)
                        .map(Self::take_task_setup_debug)
                        .unwrap_or_default();
                    if !setup_debug.is_empty() {
                        self.enqueue_debug_lines(&name, setup_debug);
                    }
                }
            }
            UIEvent::ServiceTaskStarted { name } => {
                if let Some(task) = self.tracker.get_mut(&name) {
                    task.service = true;
                }
            }
            UIEvent::TaskLive { name } => {
                if let Some(task) = self.tracker.get(&name) {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: '~',
                        status: "live".to_string(),
                        detail: format!(
                            "elapsed={}",
                            format_duration(task.start_time.elapsed().as_secs_f64())
                        ),
                    });
                }
            }
            UIEvent::TaskStepStarted {
                name,
                step_number,
                step_count,
                footer,
            } => {
                let task = self
                    .tracker
                    .tasks
                    .entry(name.clone())
                    .or_insert_with(|| TaskState::new(name, None));
                task.step_outputs.push(TaskStepOutput {
                    step_number,
                    step_count,
                    footer,
                    lines: Vec::new(),
                    debug_lines: Vec::new(),
                    debug_snapshot_indexes: HashMap::new(),
                    has_error: false,
                });
                task.active_step = Some(task.step_outputs.len() - 1);
            }
            UIEvent::ItemFinished {
                name,
                failed,
                unverified,
                cancelled,
                duration,
            } => {
                let is_daemon = self.daemons.remove(&name)
                    || self.tracker.tasks.get(&name).is_some_and(|t| t.is_daemon);

                if is_daemon {
                    if let Some(task) = self.tracker.remove(&name)
                        && self.debug_enabled
                        && !task.debug_buffer.is_empty()
                    {
                        self.enqueue_debug_lines(&name, task.debug_buffer);
                    }
                    return;
                }

                if cancelled {
                    if let Some(task) = self.tracker.remove(&name) {
                        self.task_stopped_count += 1;
                        let result = PendingLog::TaskResult {
                            kind: "task".to_string(),
                            name: name.clone(),
                            marker: if task.expanded { '\\' } else { '-' },
                            status: "stopped".to_string(),
                            detail: task_result_detail(
                                duration,
                                task.was_parallel,
                                task.warning_count,
                            ),
                        };
                        if self.debug_enabled && !task.debug_buffer.is_empty() {
                            self.enqueue_debug_lines(&name, task.debug_buffer);
                        }
                        self.enqueue(result);
                    }
                    return;
                }

                let (
                    mut lines,
                    debug_lines,
                    fenced_items,
                    important_activity,
                    activity_had_error,
                    _already_diagnosed,
                    was_parallel,
                    warning_count,
                    expanded,
                    command,
                    step_outputs,
                ) = if let Some(task) = self.tracker.remove(&name) {
                    (
                        task.buffer,
                        task.debug_buffer,
                        task.fenced_buffer,
                        task.important_activity,
                        task.activity_had_error,
                        task.diagnosed,
                        task.was_parallel,
                        task.warning_count,
                        task.expanded,
                        task.command,
                        task.step_outputs,
                    )
                } else {
                    (
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        false,
                        false,
                        false,
                        0,
                        false,
                        None,
                        Vec::new(),
                    )
                };

                if failed {
                    self.task_failure_count += 1;
                } else if unverified {
                    self.task_skipped_count += 1;
                } else if !unverified && !cancelled {
                    self.task_success_count += 1;
                }

                if failed {
                    let result = PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: if expanded { '\\' } else { '!' },
                        status: "failed".to_string(),
                        detail: task_result_detail(duration, was_parallel, warning_count),
                    };
                    if !step_outputs.is_empty() {
                        if !debug_lines.is_empty() {
                            self.enqueue_debug_lines(&name, debug_lines);
                        }
                        let last_step = step_outputs.len() - 1;
                        for (index, mut step) in step_outputs.into_iter().enumerate() {
                            if !step.debug_lines.is_empty() {
                                self.enqueue_debug_lines(&name, step.debug_lines);
                            }
                            if expanded {
                                continue;
                            }
                            if step.lines.is_empty() {
                                step.lines.push(String::new());
                            }
                            let title = format!(
                                "{}{} · step {}/{}",
                                crate::render::SYMBOL_FENCED_TASK_PREFIX,
                                name,
                                step.step_number,
                                step.step_count
                            );
                            self.enqueue(PendingLog::Fenced(
                                title,
                                step.lines,
                                step.has_error || index == last_step,
                                step.footer,
                            ));
                        }
                        self.enqueue(result);
                        return;
                    }
                    if !debug_lines.is_empty() {
                        self.enqueue_debug_lines(&name, debug_lines);
                    }
                    if expanded {
                        for (f_title, f_lines, f_err, f_label) in fenced_items {
                            self.enqueue(PendingLog::Fenced(f_title, f_lines, f_err, f_label));
                        }
                    } else {
                        for (f_title, f_lines, _, _) in fenced_items {
                            if !lines.is_empty() {
                                lines.push(String::new());
                            }
                            lines.push(f_title);
                            lines.extend(f_lines);
                        }
                        if !lines.is_empty() {
                            let title = format!("{}{}", SYMBOL_FENCED_TASK_PREFIX, name);
                            self.enqueue(PendingLog::Fenced(title, lines, true, command));
                        }
                    }
                    self.enqueue(result);
                } else if unverified {
                    let result = PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: if expanded { '\\' } else { '?' },
                        status: "skipped".to_string(),
                        detail: format!(
                            "{} reason=unverified",
                            task_result_detail(duration, was_parallel, warning_count)
                        ),
                    };
                    if self.verbose && !step_outputs.is_empty() {
                        if !debug_lines.is_empty() {
                            self.enqueue_debug_lines(&name, debug_lines);
                        }
                        for mut step in step_outputs {
                            if !step.debug_lines.is_empty() {
                                self.enqueue_debug_lines(&name, step.debug_lines);
                            }
                            if expanded {
                                continue;
                            }
                            if step.lines.is_empty() {
                                step.lines.push(String::new());
                            }
                            let title = format!(
                                "{}{} · step {}/{}",
                                crate::render::SYMBOL_FENCED_TASK_PREFIX,
                                name,
                                step.step_number,
                                step.step_count
                            );
                            self.enqueue(PendingLog::Fenced(
                                title,
                                step.lines,
                                step.has_error,
                                step.footer,
                            ));
                        }
                        self.enqueue(result);
                        return;
                    }
                    let mut debug_lines = debug_lines;
                    debug_lines.extend(step_outputs.into_iter().flat_map(|step| step.debug_lines));
                    if !debug_lines.is_empty() {
                        self.enqueue_debug_lines(&name, debug_lines);
                    }
                    for (f_title, f_lines, f_err, f_label) in fenced_items {
                        self.enqueue(PendingLog::Fenced(f_title, f_lines, f_err, f_label));
                    }
                    self.enqueue(result);
                } else {
                    let result = PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: '+',
                        status: "ok".to_string(),
                        detail: task_result_detail(duration, was_parallel, warning_count),
                    };
                    if self.verbose && !step_outputs.is_empty() {
                        if !debug_lines.is_empty() {
                            self.enqueue_debug_lines(&name, debug_lines);
                        }
                        for mut step in step_outputs {
                            if !step.debug_lines.is_empty() {
                                self.enqueue_debug_lines(&name, step.debug_lines);
                            }
                            if expanded {
                                continue;
                            }
                            if step.lines.is_empty() {
                                step.lines.push(String::new());
                            }
                            let title = format!(
                                "{}{} · step {}/{}",
                                crate::render::SYMBOL_FENCED_TASK_PREFIX,
                                name,
                                step.step_number,
                                step.step_count
                            );
                            self.enqueue(PendingLog::Fenced(
                                title,
                                step.lines,
                                step.has_error,
                                step.footer,
                            ));
                        }
                        self.enqueue(result);
                        return;
                    }
                    let mut debug_lines = debug_lines;
                    debug_lines.extend(step_outputs.into_iter().flat_map(|step| step.debug_lines));
                    if !debug_lines.is_empty() {
                        self.enqueue_debug_lines(&name, debug_lines);
                    }
                    for (f_title, f_lines, f_err, f_label) in fenced_items {
                        self.enqueue(PendingLog::Fenced(f_title, f_lines, f_err, f_label));
                    }
                    if !expanded {
                        if self.verbose && !lines.is_empty() {
                            let title = format!("{}{}", SYMBOL_FENCED_TASK_PREFIX, name);
                            self.enqueue(PendingLog::Fenced(title, lines, false, command));
                        } else if !important_activity.is_empty() {
                            let title = format!("{}{}", SYMBOL_FENCED_TASK_PREFIX, name);
                            self.enqueue(PendingLog::Fenced(
                                title,
                                important_activity,
                                activity_had_error,
                                command,
                            ));
                        }
                    }
                    self.enqueue(result);
                }
            }
            UIEvent::Activity {
                name,
                level,
                message,
            } => {
                let clean_line = message.trim_end().to_string();
                let is_daemon = self.tracker.tasks.get(&name).is_some_and(|t| t.is_daemon);
                let is_running_task = self.tracker.is_running(&name) && !is_daemon;
                let expanded_task = self
                    .tracker
                    .tasks
                    .get(&name)
                    .is_some_and(|task| task.expanded);

                if is_daemon {
                    if let Some(task) = self.tracker.get_mut(&name) {
                        if matches!(level, PipelineLogLevel::Warn) {
                            task.warning_count += 1;
                        }
                        if matches!(level, PipelineLogLevel::Error) {
                            task.daemon_had_error = true;
                        }
                        if self.run_scope.is_none()
                            || !matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                        {
                            task.daemon_output.push(clean_line.clone());
                        }
                    }
                    if self.run_scope.is_some()
                        && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                    {
                        enqueue_runtime_level(self, &name, level, clean_line);
                    } else {
                        self.enqueue(PendingLog::TaskOutput(clean_line));
                    }
                    return;
                }

                let structured_severity = self.run_scope.is_some()
                    && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error);
                if let Some(task) = self.tracker.get_mut(&name) {
                    if matches!(level, PipelineLogLevel::Warn) {
                        task.warning_count += 1;
                    }
                    let step_buffered = if !structured_severity
                        && let Some(index) = task.active_step
                        && let Some(step) = task.step_outputs.get_mut(index)
                    {
                        step.lines.push(clean_line.clone());
                        if matches!(level, PipelineLogLevel::Error) {
                            step.has_error = true;
                        }
                        true
                    } else {
                        false
                    };
                    if !step_buffered && !structured_severity {
                        task.buffer.push(clean_line.clone());
                    }
                    if !structured_severity
                        && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                    {
                        task.important_activity.push(clean_line.clone());
                    }
                    if matches!(level, PipelineLogLevel::Error) {
                        task.activity_had_error = true;
                    }
                    if structured_severity {
                        enqueue_runtime_level(self, &name, level, clean_line);
                    } else if expanded_task {
                        self.enqueue(PendingLog::TaskOutput(clean_line));
                    }
                } else if !is_running_task {
                    match level {
                        PipelineLogLevel::Info | PipelineLogLevel::Debug => {
                            if self.verbose {
                                self.enqueue(PendingLog::Info(clean_line));
                            }
                        }
                        PipelineLogLevel::Warn | PipelineLogLevel::Error
                            if self.run_scope.is_some() =>
                        {
                            enqueue_runtime_level(self, &name, level, clean_line)
                        }
                        PipelineLogLevel::Warn => self.enqueue(PendingLog::Warn(clean_line)),
                        PipelineLogLevel::Error => self.enqueue(PendingLog::Error(clean_line)),
                    }
                }
            }
            UIEvent::RawOutput { name, message } => {
                let clean_line = message.trim_end().to_string();
                if self.run_scope.is_some() && clean_line.trim().is_empty() {
                    return;
                }
                let is_daemon = self.tracker.tasks.get(&name).is_some_and(|t| t.is_daemon);
                let expanded_task = self
                    .tracker
                    .tasks
                    .get(&name)
                    .is_some_and(|task| task.expanded);
                if let Some(task) = self.tracker.get_mut(&name) {
                    let step_buffered = if let Some(index) = task.active_step
                        && let Some(step) = task.step_outputs.get_mut(index)
                    {
                        step.lines.push(clean_line.clone());
                        true
                    } else {
                        false
                    };
                    if is_daemon {
                        task.daemon_output.push(clean_line.clone());
                    } else if !step_buffered {
                        task.buffer.push(clean_line.clone());
                    }
                    if expanded_task || is_daemon {
                        self.enqueue(PendingLog::TaskOutput(clean_line.clone()));
                    }
                } else if self.verbose {
                    self.enqueue(PendingLog::Info(clean_line));
                }
            }
            UIEvent::Log {
                name,
                level,
                message,
            } => {
                let clean_line = message.trim_end().to_string();
                let is_daemon = self.tracker.tasks.get(&name).is_some_and(|t| t.is_daemon);
                let is_running_task = self.tracker.is_running(&name) && !is_daemon;
                let expanded_task = self
                    .tracker
                    .tasks
                    .get(&name)
                    .is_some_and(|task| task.expanded);

                if matches!(level, PipelineLogLevel::Debug) {
                    if self.debug_enabled {
                        if self.run_scope.is_some() {
                            enqueue_runtime_level(self, &name, level, clean_line);
                            return;
                        }
                        if is_daemon {
                            if let Some(task) = self.tracker.get_mut(&name) {
                                task.debug_buffer.push(clean_line);
                            }
                        } else if let Some(task) = self.tracker.get_mut(&name) {
                            task.debug_buffer.push(clean_line);
                        } else if !is_running_task {
                            let mut state = TaskState::new(name.clone(), None);
                            state.debug_buffer.push(clean_line);
                            self.tracker.tasks.insert(name.clone(), state);
                        }
                    }
                    return;
                }

                if is_daemon {
                    if let Some(task) = self.tracker.get_mut(&name) {
                        if matches!(level, PipelineLogLevel::Warn) {
                            task.warning_count += 1;
                        }
                        let line = match level {
                            PipelineLogLevel::Info => clean_line.clone(),
                            PipelineLogLevel::Warn if self.run_scope.is_some() => {
                                clean_line.clone()
                            }
                            PipelineLogLevel::Warn => format!("Warning  {clean_line}"),
                            PipelineLogLevel::Error => {
                                task.daemon_had_error = true;
                                if self.run_scope.is_some() || is_timestamped_event(&clean_line) {
                                    clean_line.clone()
                                } else {
                                    format!("Error  {clean_line}")
                                }
                            }
                            PipelineLogLevel::Debug => unreachable!(),
                        };
                        if self.run_scope.is_some()
                            && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                        {
                            // Structured severity is rendered after leaving the task borrow.
                        } else {
                            task.daemon_output.push(line.clone());
                            self.enqueue(PendingLog::TaskOutput(line));
                        }
                    }
                    if self.run_scope.is_some()
                        && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                    {
                        enqueue_runtime_level(self, &name, level, clean_line);
                    }
                    return;
                }

                if self.run_scope.is_some()
                    && matches!(level, PipelineLogLevel::Warn | PipelineLogLevel::Error)
                {
                    if let Some(task) = self.tracker.get_mut(&name) {
                        if matches!(level, PipelineLogLevel::Warn) {
                            task.warning_count += 1;
                        } else {
                            task.activity_had_error = true;
                            task.diagnosed = true;
                        }
                    }
                    enqueue_runtime_level(self, &name, level, clean_line);
                    return;
                }

                let should_buffer = is_running_task || self.silent_success;

                if should_buffer {
                    if let Some(task) = self.tracker.get_mut(&name) {
                        task.buffer.push(clean_line.clone());
                        if expanded_task {
                            self.enqueue(PendingLog::TaskOutput(clean_line));
                        }
                    } else if !is_running_task {
                        let mut state = TaskState::new(name.clone(), None);
                        state.buffer.push(clean_line);
                        self.tracker.tasks.insert(name.clone(), state);
                    }
                } else {
                    match level {
                        PipelineLogLevel::Debug => unreachable!(),
                        PipelineLogLevel::Info => {
                            self.enqueue(PendingLog::Info(clean_line));
                        }
                        PipelineLogLevel::Warn => {
                            self.enqueue(PendingLog::Warn(clean_line));
                        }
                        PipelineLogLevel::Error => {
                            self.enqueue(PendingLog::Error(format!("Error  {}", clean_line)));
                        }
                    }
                }
            }
            UIEvent::StructuralDebug {
                name,
                message,
                snapshot_key,
            } => {
                if !self.debug_enabled {
                    return;
                }
                let clean_line = message.trim_end().to_string();
                if self.run_scope.is_some()
                    && self.tracker.is_running(&name)
                    && is_task_setup_debug(&clean_line)
                {
                    self.enqueue_debug_lines(&name, vec![clean_line]);
                    return;
                }
                let task = self
                    .tracker
                    .tasks
                    .entry(name.clone())
                    .or_insert_with(|| TaskState::new(name, None));
                // A command step already prints the complete command in its
                // `(cmd)` footer. The subprocess-start debug record repeats
                // that command, so keep the other subprocess diagnostics but
                // omit this duplicate while a command step is active.
                let command_is_in_footer = task
                    .active_step
                    .and_then(|index| task.step_outputs.get(index))
                    .and_then(|step| step.footer.as_deref())
                    .or(task.command.as_deref())
                    .is_some_and(|footer| footer.starts_with("(cmd) "));
                if command_is_in_footer && clean_line.starts_with("[E_601]") {
                    return;
                }
                if let Some(index) = task.active_step
                    && let Some(step) = task.step_outputs.get_mut(index)
                {
                    if let Some(key) = snapshot_key {
                        if let Some(index) = step.debug_snapshot_indexes.get(&key).copied() {
                            step.debug_lines[index] = clean_line;
                        } else {
                            let index = step.debug_lines.len();
                            step.debug_lines.push(clean_line);
                            step.debug_snapshot_indexes.insert(key, index);
                        }
                    } else {
                        step.debug_lines.push(clean_line);
                    }
                    return;
                }
                if let Some(key) = snapshot_key {
                    if let Some(index) = task.debug_snapshot_indexes.get(&key).copied() {
                        task.debug_buffer[index] = clean_line;
                    } else {
                        let index = task.debug_buffer.len();
                        task.debug_buffer.push(clean_line);
                        task.debug_snapshot_indexes.insert(key, index);
                    }
                } else {
                    task.debug_buffer.push(clean_line);
                }
            }
            UIEvent::Diagnostic {
                item_name,
                diagnostic,
                message,
            } => {
                if self.run_scope.is_some() {
                    let task_name = if self.tracker.is_running(&item_name)
                        || self.daemons.contains(&item_name)
                    {
                        item_name.clone()
                    } else {
                        self.tracker
                            .running_tasks
                            .iter()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| item_name.clone())
                    };
                    enqueue_diagnostic(self, &task_name, &diagnostic, &message);
                    if let Some(task) = self.tracker.get_mut(&task_name) {
                        task.diagnosed = true;
                    }
                    return;
                }
                let mut lines = Vec::new();
                for line in message.lines() {
                    if !line.is_empty() {
                        lines.push(line.to_string());
                    }
                }
                if let Some(hint_str) = &diagnostic.hint {
                    lines.push(String::new());
                    for line in hint_str.lines() {
                        lines.push(line.to_string());
                    }
                }
                if diagnostic.location.is_some()
                    && let Some(snippet) = crate::diagnostics::snippet::SnippetRenderer::new()
                        .render(&diagnostic, &message)
                {
                    lines.push(String::new());
                    lines.extend(snippet);
                }
                let title = diagnostic.title;
                let fenced_title = if title.starts_with("(error)") {
                    title
                } else {
                    format!("{}{}", SYMBOL_FENCED_ERROR_PREFIX, title)
                };
                let is_named_task = self
                    .tracker
                    .tasks
                    .get(&item_name)
                    .is_some_and(|task| task.is_daemon)
                    || self.tracker.is_running(&item_name);
                let target_task = if is_named_task {
                    self.tracker.get_mut(&item_name)
                } else {
                    self.tracker.get_latest_running_task_mut()
                };

                if let Some(task) = target_task {
                    if task.is_daemon {
                        task.daemon_had_error = true;
                        task.daemon_output.push(fenced_title);
                        task.daemon_output.extend(lines);
                    } else {
                        if let Some(index) = task.active_step
                            && let Some(step) = task.step_outputs.get_mut(index)
                        {
                            step.lines.push(fenced_title.clone());
                            step.lines.extend(lines.iter().cloned());
                            step.has_error = true;
                        }
                        task.fenced_buffer.push((
                            fenced_title,
                            lines,
                            true,
                            Some("aborted".into()),
                        ));
                    }
                    task.diagnosed = true;
                } else {
                    self.enqueue(PendingLog::Fenced(
                        fenced_title,
                        lines,
                        true,
                        Some("aborted".into()),
                    ));
                    self.tracker.mark_diagnosed(&item_name);
                }
            }
            UIEvent::PhaseDiagnostic {
                phase_name,
                diagnostic,
                message,
            } => {
                if self.run_scope.is_some() {
                    self.flush_phase_debug_before_diagnostic(&phase_name);
                    enqueue_diagnostic(self, &phase_name, &diagnostic, &message);
                    if let Some(task) = self.tracker.get_mut(&phase_name) {
                        task.diagnosed = true;
                    }
                    return;
                }
                let mut lines = Vec::new();
                for line in message.lines() {
                    if !line.is_empty() {
                        lines.push(line.to_string());
                    }
                }
                if let Some(hint) = &diagnostic.hint {
                    lines.push(String::new());
                    lines.extend(hint.lines().map(str::to_owned));
                }
                if diagnostic.location.is_some()
                    && let Some(snippet) = crate::diagnostics::snippet::SnippetRenderer::new()
                        .render(&diagnostic, &message)
                {
                    lines.push(String::new());
                    lines.extend(snippet);
                }
                if let Some(phase) = self.tracker.get_mut(&phase_name) {
                    phase.buffer.extend(lines);
                    phase.activity_had_error = true;
                    phase.diagnosed = true;
                } else {
                    self.enqueue(PendingLog::Fenced(
                        format!("{}{}", SYMBOL_FENCED_ERROR_PREFIX, phase_name),
                        lines,
                        true,
                        Some("aborted".into()),
                    ));
                    self.tracker.mark_diagnosed(&phase_name);
                }
            }
            UIEvent::PlannedOperation { message } => {
                let text = self.mode.accent_style().apply_to(&message).to_string();
                self.enqueue(PendingLog::Info(text));
            }
            UIEvent::Progress { message } => {
                self.global_progress = Some(message);
            }
            UIEvent::PipelineState { success } => {
                if !success {
                    let orphaned: Vec<String> =
                        self.tracker.running_tasks.iter().cloned().collect();
                    for name in orphaned {
                        if let Some(task) = self.tracker.remove(&name) {
                            self.task_failure_count += 1;
                            self.enqueue(PendingLog::TaskResult {
                                kind: "task".to_string(),
                                name: name.clone(),
                                marker: if task.expanded { '\\' } else { '!' },
                                status: "failed".to_string(),
                                detail: format!(
                                    "reason=run_failed elapsed={}",
                                    format_duration(task.start_time.elapsed().as_secs_f64())
                                ),
                            });
                            if !task.debug_buffer.is_empty() {
                                self.enqueue_debug_lines(&name, task.debug_buffer);
                            }
                            if !task.step_outputs.is_empty() {
                                let last_step = task.step_outputs.len() - 1;
                                for (index, mut step) in task.step_outputs.into_iter().enumerate() {
                                    if step.lines.is_empty() {
                                        step.lines.push(String::new());
                                    }
                                    let title = format!(
                                        "{}{} · step {}/{}",
                                        crate::render::SYMBOL_FENCED_TASK_PREFIX,
                                        name,
                                        step.step_number,
                                        step.step_count
                                    );
                                    self.enqueue(PendingLog::Fenced(
                                        title,
                                        step.lines,
                                        step.has_error || index == last_step,
                                        step.footer,
                                    ));
                                }
                            } else if !task.buffer.is_empty() {
                                let title = format!("{}{}", SYMBOL_FENCED_TASK_PREFIX, name);
                                self.enqueue(PendingLog::Fenced(
                                    title,
                                    task.buffer,
                                    true,
                                    task.command,
                                ));
                            } else {
                                for (f_title, f_lines, f_err, f_label) in task.fenced_buffer {
                                    self.enqueue(PendingLog::Fenced(
                                        f_title, f_lines, f_err, f_label,
                                    ));
                                }
                            }
                        }
                    }
                }
                self.finished = true;
                self.success = Some(success);
            }
            UIEvent::TaskDaemonStarted {
                name,
                startup_duration,
                status_message,
            } => {
                self.daemons.insert(name.clone());
                self.tracker.running_tasks.remove(&name);
                let (display_name, was_expanded, command) =
                    if let Some(task) = self.tracker.tasks.get_mut(&name) {
                        task.is_daemon = true;
                        let was_expanded = task.expanded;
                        task.expanded = true;
                        if self.verbose {
                            task.daemon_output.append(&mut task.buffer);
                        } else {
                            task.daemon_output
                                .extend(task.important_activity.iter().cloned());
                        }
                        (
                            task.display_name.clone(),
                            was_expanded,
                            task.command.clone(),
                        )
                    } else {
                        (name.clone(), false, None)
                    };

                if !was_expanded {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "task".to_string(),
                        name: name.clone(),
                        marker: '>',
                        status: "started".to_string(),
                        detail: command
                            .map(|command| command_detail(&command))
                            .unwrap_or_else(|| "kind=service".to_string()),
                    });
                }

                self.enqueue(PendingLog::DaemonStarted {
                    task_name: name,
                    display_name,
                    startup_duration,
                    status_message,
                });
            }
            UIEvent::TaskDaemonStatus {
                name,
                status_message,
            } => {
                self.enqueue(PendingLog::DaemonStatus {
                    name,
                    status_message,
                });
            }
            UIEvent::TaskDaemonStopped {
                name,
                duration,
                failed,
            } => {
                let (mut output, raw_output, debug_lines, has_error, command, expanded, warnings) =
                    self.tracker
                        .tasks
                        .get_mut(&name)
                        .map(|task| {
                            (
                                task.daemon_output.clone(),
                                task.buffer.clone(),
                                std::mem::take(&mut task.debug_buffer),
                                task.daemon_had_error,
                                task.command.clone(),
                                task.expanded,
                                task.warning_count,
                            )
                        })
                        .unwrap_or_else(|| {
                            (Vec::new(), Vec::new(), Vec::new(), false, None, false, 0)
                        });

                if failed || has_error {
                    self.task_failure_count += 1;
                } else {
                    self.task_stopped_count += 1;
                }

                if failed && !raw_output.is_empty() {
                    output.extend(raw_output);
                }

                if self.debug_enabled && !debug_lines.is_empty() {
                    self.enqueue_debug_lines(&name, debug_lines);
                }

                if let Some(task) = self.tracker.tasks.get_mut(&name) {
                    task.debug_snapshot_indexes.clear();
                }

                if !expanded && !output.is_empty() {
                    let title = format!("{}{}", SYMBOL_FENCED_TASK_PREFIX, name);
                    self.enqueue(PendingLog::Fenced(
                        title,
                        output,
                        failed || has_error,
                        command,
                    ));
                }
                self.enqueue(PendingLog::DaemonStopped {
                    name,
                    duration,
                    failed: failed || has_error,
                    warnings,
                });
            }
            UIEvent::Header {
                version,
                mode,
                os,
                arch,
                shell,
            } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Header {
                        version,
                        mode,
                        os,
                        arch,
                        shell,
                    });
                }
            }
            UIEvent::WorkspaceHeader { version, workspace } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::WorkspaceHeader { version, workspace });
                }
            }
            UIEvent::Footer { command, flags } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Footer { command, flags });
                }
            }
            UIEvent::Intro { title } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Intro(title));
                }
            }
            UIEvent::Summary { title, items } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Summary(title, items));
                }
            }
            UIEvent::Step { message } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Step(message));
                }
            }
            UIEvent::Remark { message } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Remark(message));
                }
            }
            UIEvent::Outro { message } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::Outro(message));
                }
            }
            UIEvent::OutroCancel { message } => {
                if self.run_scope.is_none() {
                    self.enqueue(PendingLog::OutroCancel(message));
                }
            }
            UIEvent::Error { message } => {
                if let Some(name) = &self.run_scope {
                    self.enqueue(PendingLog::TaskResult {
                        kind: "run".to_string(),
                        name: name.clone(),
                        marker: '|',
                        status: "error".to_string(),
                        detail: format!("message={message}"),
                    });
                } else {
                    self.enqueue(PendingLog::Error(message));
                }
            }
            UIEvent::Fenced {
                title,
                lines,
                footer_label,
            } => {
                if self.run_scope.is_some() {
                    self.enqueue(PendingLog::Fenced(title, lines, false, footer_label));
                } else if let Some(task) = self.tracker.get_latest_running_task_mut() {
                    if let Some(index) = task.active_step
                        && let Some(step) = task.step_outputs.get_mut(index)
                    {
                        step.lines.push(title.clone());
                        step.lines.extend(lines.iter().cloned());
                    }
                    task.fenced_buffer.push((title, lines, false, footer_label));
                } else {
                    self.enqueue(PendingLog::Fenced(title, lines, false, footer_label));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evin_diagnostic::{Diagnostic, IssueCode};

    #[test]
    fn test_pipeline_state_clears_running_tasks_on_failure() {
        let mut state = PipelineState::new(Mode::Normal, false, false, false);
        state.ingest(UIEvent::ItemStarted {
            name: "task_a".to_string(),
            description: Some("Task A".to_string()),
            command: None,
        });
        state.ingest(UIEvent::ItemStarted {
            name: "task_b".to_string(),
            description: Some("Task B".to_string()),
            command: None,
        });

        assert_eq!(state.tracker.running_count(), 2);

        // Task A finishes with error
        state.ingest(UIEvent::ItemFinished {
            name: "task_a".to_string(),
            failed: true,
            unverified: false,
            cancelled: false,
            duration: std::time::Duration::from_millis(100),
        });

        assert_eq!(state.tracker.running_count(), 1);
        assert!(state.tracker.is_running("task_b"));

        // Pipeline fails - task_b was aborted without ItemFinished
        state.ingest(UIEvent::PipelineState { success: false });

        assert_eq!(state.tracker.running_count(), 0);
        assert!(!state.tracker.is_running("task_b"));
        assert!(state.finished);
        assert_eq!(state.success, Some(false));
    }

    #[test]
    fn pipeline_diagnostics_preserve_source_snippets_inside_the_fence() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pipeline/state.rs");
        let source = std::fs::read_to_string(path).unwrap();
        let offset = source
            .find("pipeline_diagnostics_preserve_source_snippets")
            .unwrap();
        let diagnostic = Diagnostic::new(
            "Configuration Error",
            IssueCode::new("issue-action-config-invalid"),
        )
        .with_file_span(path, offset, 8, Some("invalid option".into()));
        let mut state = PipelineState::new(Mode::Normal, false, false, false);
        state.ingest(UIEvent::ItemStarted {
            name: "Resolving configuration".into(),
            description: None,
            command: None,
        });

        state.ingest(UIEvent::Diagnostic {
            item_name: "Pipeline".into(),
            diagnostic,
            message: "Unknown field `tile`.".into(),
        });

        let lines = &state
            .tracker
            .get("Resolving configuration")
            .unwrap()
            .fenced_buffer[0]
            .1;
        assert!(
            lines
                .iter()
                .any(|line| line.contains("src/pipeline/state.rs"))
        );
        assert!(lines.iter().any(|line| line.contains("invalid option")));
    }

    #[test]
    fn test_daemon_task_captures_logs_and_suppresses_duplicate_finish_line() {
        let mut state = PipelineState::new(Mode::Debug, false, true, true);

        // Start serve-docs task
        state.ingest(UIEvent::ItemStarted {
            name: "serve-docs".to_string(),
            description: Some("Serve Docs".to_string()),
            command: None,
        });

        // Pre-daemon debug log & info log
        state.ingest(UIEvent::Log {
            name: "serve-docs".to_string(),
            level: PipelineLogLevel::Debug,
            message: "[E_202] debug pre-daemon".to_string(),
        });
        state.ingest(UIEvent::Log {
            name: "serve-docs".to_string(),
            level: PipelineLogLevel::Info,
            message: "Building site assets...".to_string(),
        });

        // Transition into Daemon Started
        state.ingest(UIEvent::TaskDaemonStarted {
            name: "serve-docs".to_string(),
            startup_duration: std::time::Duration::from_millis(50),
            status_message: "Running on http://127.0.0.1:3000".to_string(),
        });

        // The task start and pre-daemon output are already in scrollback; debug
        // output waits for its single final debug block.
        let logs: Vec<_> = state.pending_output.iter().map(|l| &l.log).collect();
        assert!(logs.iter().any(|log| matches!(
            log,
            PendingLog::TaskResult { name, marker: '>', status, .. }
                if name == "serve-docs" && status == "started"
        )));
        assert!(logs.iter().any(|log| matches!(
            log,
            PendingLog::TaskOutput(line) if line == "Building site assets..."
        )));
        assert!(
            logs.iter()
                .any(|log| matches!(log, PendingLog::DaemonStarted { .. }))
        );
        assert_eq!(
            state.tracker.get("serve-docs").unwrap().daemon_output,
            ["Building site assets..."]
        );

        // Post-start daemon logs stream as body lines, never as top-level
        // info/error records.
        state.ingest(UIEvent::Log {
            name: "serve-docs".to_string(),
            level: PipelineLogLevel::Info,
            message: "Scanning documentation files...".to_string(),
        });
        state.ingest(UIEvent::Log {
            name: "serve-docs".to_string(),
            level: PipelineLogLevel::Error,
            message: "Documentation rebuild failed".to_string(),
        });
        state.ingest(UIEvent::Log {
            name: "serve-docs".to_string(),
            level: PipelineLogLevel::Debug,
            message: "[E_701] debug during daemon".to_string(),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "serve-docs".to_string(),
            message: "[E_551] scans=1 pages=10".to_string(),
            snapshot_key: Some("docs.scan".to_string()),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "serve-docs".to_string(),
            message: "[E_551] scans=2 pages=11".to_string(),
            snapshot_key: Some("docs.scan".to_string()),
        });
        let task = state.tracker.get("serve-docs").unwrap();
        assert!(
            task.daemon_output
                == [
                    "Building site assets...",
                    "Scanning documentation files...",
                    "Error  Documentation rebuild failed",
                ]
        );
        assert!(task.daemon_had_error);
        assert!(
            !state
                .pending_output
                .iter()
                .any(|line| matches!(line.log, PendingLog::Info(_) | PendingLog::Error(_)))
        );

        // Emit DaemonStopped and ItemFinished
        state.ingest(UIEvent::TaskDaemonStopped {
            name: "serve-docs".to_string(),
            duration: std::time::Duration::from_secs(5),
            failed: false,
        });
        state.ingest(UIEvent::ItemFinished {
            name: "serve-docs".to_string(),
            failed: false,
            unverified: false,
            cancelled: false,
            duration: std::time::Duration::from_secs(5),
        });

        // Verify no duplicate PendingLog::Success was enqueued by ItemFinished
        let final_logs: Vec<_> = state.pending_output.iter().map(|l| &l.log).collect();
        assert!(final_logs.iter().any(|log| matches!(
            log,
            PendingLog::TaskOutput(line) if line.contains("Error  Documentation rebuild failed")
        )));
        assert!(
            !final_logs
                .iter()
                .any(|log| matches!(log, PendingLog::Fenced(..)))
        );
        assert!(final_logs.iter().any(|log| matches!(
            log,
            PendingLog::Debug(lines)
                if lines == &[
                    "[E_202] debug pre-daemon",
                    "[E_701] debug during daemon",
                    "[E_551] scans=2 pages=11",
                ]
        )));
        let success_count = final_logs
            .iter()
            .filter(|l| matches!(l, PendingLog::Success(_)))
            .count();
        assert_eq!(
            success_count, 0,
            "ItemFinished should not enqueue PendingLog::Success for daemon task"
        );
    }

    #[test]
    fn structural_debug_snapshots_replace_in_place_and_remain_task_local() {
        let mut state = PipelineState::new(Mode::Debug, false, true, true);
        for task in ["docs", "api"] {
            state.ingest(UIEvent::ItemStarted {
                name: task.to_string(),
                description: None,
                command: None,
            });
        }
        state.ingest(UIEvent::StructuralDebug {
            name: "docs".to_string(),
            message: "[E_109] overrides=2".to_string(),
            snapshot_key: None,
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "docs".to_string(),
            message: "[E_551] scans=1 pages=10".to_string(),
            snapshot_key: Some("docs.scan".to_string()),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "docs".to_string(),
            message: "[E_552] audits=1 links=4".to_string(),
            snapshot_key: Some("docs.links".to_string()),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "docs".to_string(),
            message: "[E_551] scans=3 pages=12".to_string(),
            snapshot_key: Some("docs.scan".to_string()),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "api".to_string(),
            message: "[E_551] scans=1 pages=2".to_string(),
            snapshot_key: Some("docs.scan".to_string()),
        });

        assert_eq!(
            state.tracker.get("docs").unwrap().debug_buffer,
            [
                "[E_109] overrides=2",
                "[E_551] scans=3 pages=12",
                "[E_552] audits=1 links=4",
            ]
        );
        assert_eq!(
            state.tracker.get("api").unwrap().debug_buffer,
            ["[E_551] scans=1 pages=2"]
        );

        state.ingest(UIEvent::ItemFinished {
            name: "docs".to_string(),
            failed: false,
            unverified: false,
            cancelled: false,
            duration: std::time::Duration::from_millis(1),
        });
        assert!(state.pending_output.iter().any(|line| matches!(
            &line.log,
            PendingLog::Debug(lines) if lines == &[
                "[E_109] overrides=2",
                "[E_551] scans=3 pages=12",
                "[E_552] audits=1 links=4",
            ]
        )));
    }

    #[test]
    fn daemon_preserves_timestamped_error_events_without_a_generic_prefix() {
        let mut state = PipelineState::new(Mode::Normal, false, false, true);
        state.ingest(UIEvent::ItemStarted {
            name: "docs:serve".to_string(),
            description: None,
            command: None,
        });
        state.ingest(UIEvent::TaskDaemonStarted {
            name: "docs:serve".to_string(),
            startup_duration: std::time::Duration::from_millis(1),
            status_message: "Watching documentation changes".to_string(),
        });
        state.ingest(UIEvent::Activity {
            name: "docs:serve".to_string(),
            level: PipelineLogLevel::Error,
            message: "14:33:02  rebuild  failed".to_string(),
        });

        let task = state.tracker.get("docs:serve").unwrap();
        assert_eq!(task.daemon_output, ["14:33:02  rebuild  failed"]);
        assert!(task.daemon_had_error);
    }

    #[test]
    fn daemon_streams_lifecycle_activity_without_verbose_output() {
        let mut state = PipelineState::new(Mode::Normal, false, false, false);
        state.ingest(UIEvent::ItemStarted {
            name: "docs:serve".to_string(),
            description: None,
            command: None,
        });
        for message in [
            "22:44:20  scan    Scanning documentation files...",
            "22:44:20  audit   Auditing internal links and anchor IDs...",
            "22:44:20  ready   Documentation site generated",
        ] {
            state.ingest(UIEvent::Activity {
                name: "docs:serve".to_string(),
                level: PipelineLogLevel::Info,
                message: message.to_string(),
            });
        }
        state.ingest(UIEvent::TaskDaemonStarted {
            name: "docs:serve".to_string(),
            startup_duration: std::time::Duration::from_millis(1),
            status_message: "Watching documentation changes".to_string(),
        });
        state.ingest(UIEvent::Activity {
            name: "docs:serve".to_string(),
            level: PipelineLogLevel::Info,
            message: "22:44:21  scan    Scanning documentation files...".to_string(),
        });
        state.ingest(UIEvent::Activity {
            name: "docs:serve".to_string(),
            level: PipelineLogLevel::Warn,
            message: "22:44:21  warning A recoverable rebuild warning".to_string(),
        });

        assert_eq!(
            state.tracker.get("docs:serve").unwrap().daemon_output,
            [
                "22:44:21  scan    Scanning documentation files...",
                "22:44:21  warning A recoverable rebuild warning"
            ]
        );
    }

    #[test]
    fn daemon_lifecycle_uses_the_task_description_as_its_display_name() {
        let mut state = PipelineState::new(Mode::Normal, false, false, true);
        state.ingest(UIEvent::ItemStarted {
            name: "docs:serve".to_string(),
            description: Some("Serve live-reloading documentation dev server".to_string()),
            command: Some("evin/docs@v1".to_string()),
        });
        state.ingest(UIEvent::TaskDaemonStarted {
            name: "docs:serve".to_string(),
            startup_duration: std::time::Duration::from_millis(1),
            status_message: "Watching documentation changes".to_string(),
        });

        assert!(matches!(
            &state.pending_output[0].log,
            PendingLog::TaskResult { kind, name, marker: '>', status, detail }
                if kind == "task" && name == "docs:serve" && status == "started"
                    && detail == "$ evin/docs@v1"
        ));
        assert!(state.pending_output.iter().any(|line| matches!(
            &line.log,
            PendingLog::DaemonStarted { task_name, display_name, .. }
                if task_name == "docs:serve"
                    && display_name == "Serve live-reloading documentation dev server"
        )));
    }

    fn completed_activity_state(verbose: bool, debug: bool) -> PipelineState {
        let mut state = PipelineState::new(Mode::Normal, false, debug, verbose);
        state.ingest(UIEvent::ItemStarted {
            name: "build".into(),
            description: None,
            command: Some("./scripts/build".into()),
        });
        state.ingest(UIEvent::Activity {
            name: "build".into(),
            level: PipelineLogLevel::Info,
            message: "12:00:00  build   compiling".into(),
        });
        state.ingest(UIEvent::RawOutput {
            name: "build".into(),
            message: "compiler output".into(),
        });
        state.ingest(UIEvent::Activity {
            name: "build".into(),
            level: PipelineLogLevel::Warn,
            message: "12:00:01  quality Warning: generated fallback".into(),
        });
        state.ingest(UIEvent::StructuralDebug {
            name: "build".into(),
            message: "[E_554] renders=1".into(),
            snapshot_key: Some("docs.output".into()),
        });
        state.ingest(UIEvent::ItemFinished {
            name: "build".into(),
            failed: false,
            unverified: false,
            cancelled: false,
            duration: std::time::Duration::from_millis(1),
        });
        state
    }

    #[test]
    fn activity_raw_output_and_debug_follow_the_four_mode_matrix() {
        for (verbose, debug) in [(false, false), (true, false), (false, true), (true, true)] {
            let state = completed_activity_state(verbose, debug);
            let fences = state
                .pending_output
                .iter()
                .filter_map(|line| match &line.log {
                    PendingLog::Fenced(_, lines, _, _) => Some(lines),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if verbose {
                assert!(fences.is_empty(), "expanded task output streams in place");
                for expected in ["compiling", "compiler output", "generated fallback"] {
                    assert!(state.pending_output.iter().any(|line| matches!(
                        &line.log,
                        PendingLog::TaskOutput(text) if text.contains(expected)
                    )));
                }
            } else {
                assert_eq!(fences.len(), 1, "verbose={verbose} debug={debug}");
                assert!(
                    fences[0]
                        .iter()
                        .any(|line| line.contains("generated fallback"))
                );
            }
            assert_eq!(
                state
                    .pending_output
                    .iter()
                    .any(|line| matches!(line.log, PendingLog::Debug(_))),
                debug
            );
        }
    }
}
