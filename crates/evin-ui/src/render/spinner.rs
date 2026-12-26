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

use super::*;
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;
use tokio::time::Duration;

pub struct Spinner {
    state: Arc<Mutex<SpinnerState>>,
    join_handle: Option<JoinHandle<()>>,
    backend: std::sync::Arc<dyn OutputBackend>,
    layout: Layout,
    output_lock: Arc<tokio::sync::Mutex<()>>,
}

struct SpinnerState {
    message: String,
    running: bool,
    cleared: bool,
    start_time: Option<std::time::Instant>,
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new(Layout::current())
    }
}

impl Spinner {
    pub fn new(layout: Layout) -> Self {
        Self::with_backend(layout, std::sync::Arc::new(StderrBackend))
    }

    pub fn with_backend(layout: Layout, backend: std::sync::Arc<dyn OutputBackend>) -> Self {
        let state = Arc::new(Mutex::new(SpinnerState {
            message: String::new(),
            running: false,
            cleared: false,
            start_time: None,
        }));

        Self {
            state,
            join_handle: None,
            backend,
            layout,
            output_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn is_running(&self) -> bool {
        if let Ok(state) = self.state.lock() {
            state.running
        } else {
            false
        }
    }

    pub fn start(&mut self, message: &str) {
        self.start_with_timer(message, std::time::Instant::now());
    }

    pub fn start_with_timer(&mut self, message: &str, start_time: std::time::Instant) {
        // A watch restart can start a new session on the same presenter.
        // Never leave the previous animation loop attached to shared state.
        if let Some(handle) = self.join_handle.take() {
            handle.abort();
        }

        {
            let mut state = self.state.lock().unwrap();
            state.message = message.to_string();
            state.running = true;
            state.cleared = false;
            state.start_time = Some(start_time);
        }

        if !self.backend.is_terminal() {
            return;
        }

        let _ = console::Term::stderr().hide_cursor();

        let state_clone = self.state.clone();
        let backend_clone = self.backend.clone();
        let output_lock = self.output_lock.clone();
        let layout = self.layout;
        self.join_handle = Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(80)).await;

                let mut state_msg = String::new();
                let mut cleared = false;
                let mut start_time = None;

                {
                    let state = state_clone.lock().unwrap();
                    if !state.running {
                        break;
                    }

                    if state.cleared {
                        cleared = true;
                    } else {
                        state_msg = state.message.clone();
                        start_time = state.start_time;
                    }
                }

                if cleared {
                    continue;
                }

                let color = ansi::ansi_enabled(backend_clone.is_terminal());
                let elapsed = start_time
                    .map(|start| crate::utils::format_duration(start.elapsed().as_secs_f64()));
                let line = format_live_progress_line(layout, color, &state_msg, elapsed.as_deref());

                let _output_guard = output_lock.lock().await;
                {
                    let state = state_clone.lock().unwrap();
                    if state.cleared || !state.running {
                        continue;
                    }
                }
                backend_clone.clear_line().await;
                backend_clone.write_str(&line).await;
                backend_clone.flush().await;
            }
        }));
    }

    pub fn set_message(&self, message: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.message = message.to_string();
            state.cleared = false;
        }
    }

    pub fn set_message_with_timer(&self, message: &str, start_time: std::time::Instant) {
        if let Ok(mut state) = self.state.lock() {
            state.message = message.to_string();
            state.cleared = false;
            state.start_time = Some(start_time);
        }
    }

    pub async fn clear(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.cleared = true;
        }
        let _output_guard = self.output_lock.lock().await;
        self.backend.clear_line().await;
        self.backend.flush().await;
    }

    pub fn unclear(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.cleared = false;
        }
    }

    pub async fn stop(&mut self) {
        {
            if let Ok(mut state) = self.state.lock() {
                state.running = false;
            }
        }

        if let Some(handle) = self.join_handle.take() {
            let _ = handle.await;
        }

        if self.backend.is_terminal() {
            let _ = console::Term::stderr().show_cursor();
        }
        self.backend.clear_line().await;
        self.backend.flush().await;
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.running = false;
        }
        if let Some(handle) = self.join_handle.take() {
            handle.abort();
        }
        if self.backend.is_terminal() {
            let _ = console::Term::stderr().show_cursor();
        }
        let backend = self.backend.clone();
        tokio::spawn(async move {
            backend.clear_line().await;
        });
    }
}

pub(crate) fn format_live_progress_line(
    layout: Layout,
    color: bool,
    state_msg: &str,
    elapsed: Option<&str>,
) -> String {
    let marker = ansi::paint(color, ansi::SGR_GREEN, ">");
    let plain_suffix = elapsed
        .map(|duration| format!("  elapsed={duration}"))
        .unwrap_or_default();
    let styled_suffix = elapsed
        .map(|duration| {
            format!(
                "  {}{}",
                ansi::paint(color, ansi::SGR_DIM, "elapsed="),
                ansi::paint(color, ansi::SGR_TEXT, duration)
            )
        })
        .unwrap_or_default();

    if let Some((scope_raw, rest)) = state_msg.split_once(" started")
        && scope_raw.starts_with('[')
        && scope_raw.ends_with(']')
    {
        let field_width: usize = 22;
        let max_scope_width = field_width - 1;
        let scope_plain = if console::measure_text_width(scope_raw) > max_scope_width {
            let inner = scope_raw.trim_end_matches(']');
            let capacity = max_scope_width.saturating_sub(4);
            format!("{}...]", inner.chars().take(capacity).collect::<String>())
        } else {
            scope_raw.to_string()
        };
        let scope_padding =
            " ".repeat(field_width.saturating_sub(console::measure_text_width(&scope_plain)));
        let styled_scope = ansi::paint(color, ansi::SGR_SCOPE, &scope_plain);
        let styled_status = ansi::paint(color, ansi::SGR_TEXT, "started");
        let status_padding = " ".repeat(9usize.saturating_sub("started".len()));
        let detail_plain = rest.trim_start();
        let detail_styled = if detail_plain.is_empty() {
            String::new()
        } else {
            let reserved = 2 + field_width + 9 + console::measure_text_width(&plain_suffix);
            let fitted = layout.fit_single_line(detail_plain, reserved);
            if let Some(cmd) = fitted.strip_prefix("$ ") {
                format!(
                    "{} {}",
                    ansi::paint(color, ansi::SGR_DIM, "$"),
                    ansi::paint(color, ansi::SGR_TEXT, cmd)
                )
            } else {
                ansi::paint(color, ansi::SGR_TEXT, &fitted)
            }
        };
        return format!(
            "{marker} {styled_scope}{scope_padding}{styled_status}{status_padding}{detail_styled}{styled_suffix}"
        );
    }

    let reserved_width = 2 + console::measure_text_width(&plain_suffix);
    let msg = layout.fit_single_line(state_msg, reserved_width);
    format!(
        "{marker} {}{styled_suffix}",
        ansi::paint(color, ansi::SGR_TEXT, &msg)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_progress_line_aligns_started_at_column_25_and_respects_color_flag() {
        let layout = Layout::with_width(80);
        let plain = format_live_progress_line(
            layout,
            false,
            "[task:build] started $ cargo build --workspace",
            Some("3.2s"),
        );
        assert!(!plain.contains('\x1b'));
        assert_eq!(plain.find("started"), Some(24), "{plain}");
        assert!(plain.contains("$ cargo build --workspace"));
        assert!(plain.contains("elapsed=3.2s"));

        let colored = format_live_progress_line(
            layout,
            true,
            "[task:build] started $ cargo build --workspace",
            Some("3.2s"),
        );
        assert!(!colored.contains("\x1b[38;5;"), "{colored}");
        assert!(colored.starts_with("\x1b[32m>\x1b[0m \x1b[97m[task:build]\x1b[0m"));
        assert!(colored.contains("\x1b[90m$\x1b[0m"));
        assert!(colored.contains("\x1b[90melapsed=\x1b[0m\x1b[37m3.2s\x1b[0m"));
        assert_eq!(console::strip_ansi_codes(&colored), plain);
    }
}
