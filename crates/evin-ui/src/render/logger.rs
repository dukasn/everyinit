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
use std::fmt::Display;

#[derive(Clone, Copy)]
struct ScopeEventOptions {
    timestamp: bool,
    indent_continuations: bool,
    single_line: bool,
}

pub struct Logger {
    layout: Layout,
    theme: Theme,
    backend: std::sync::Arc<dyn OutputBackend>,
}

impl Logger {
    pub fn new(layout: Layout, backend: std::sync::Arc<dyn OutputBackend>) -> Self {
        Self {
            layout,
            theme: Theme::default(),
            backend,
        }
    }

    fn preserves_ansi(&self) -> bool {
        self.backend.is_terminal() || std::env::var_os("EVIN_TAPE").is_some()
    }

    fn ansi(code: u8, value: &str) -> String {
        Self::ansi_sequence(&code.to_string(), value)
    }

    fn ansi_sequence(codes: &str, value: &str) -> String {
        if console::colors_enabled() || std::env::var_os("EVIN_TAPE").is_some() {
            format!("\x1b[{codes}m{value}\x1b[0m")
        } else {
            value.to_owned()
        }
    }

    fn lifecycle_style(status: &str) -> String {
        let code = match status {
            "started" | "watching" => 37,
            "ok" => 32,
            "ready" | "live" => 92,
            "change" => 95,
            "stopped" | "waiting" | "warn" => 33,
            "failed" | "error" => 91,
            "critical" => 91,
            "info" => 36,
            "note" => 90,
            _ => 37,
        };
        if status == "critical" {
            if console::colors_enabled() || std::env::var_os("EVIN_TAPE").is_some() {
                format!("\x1b[1;{code}m{status}\x1b[0m")
            } else {
                status.to_owned()
            }
        } else {
            Self::ansi(code, status)
        }
    }

    fn detail_style(detail: &str, status: &str) -> String {
        detail
            .split_inclusive(char::is_whitespace)
            .map(|part| {
                let token = part.trim();
                if token.is_empty() {
                    return part.to_owned();
                }
                let leading = part.len() - part.trim_start().len();
                let trailing = part.len() - part.trim_end().len();
                let content = &part[leading..part.len() - trailing];
                let styled = if content.starts_with("[E_") || content.starts_with("[W_") {
                    Self::ansi(90, content)
                } else if let Some((key, value)) = content.split_once('=') {
                    let value_code = match key {
                        "path" | "paths" | "source" | "source_dir" | "location" | "cwd"
                        | "workspace_root" | "uses" => 35,
                        "url" => 92,
                        "reason" | "signal" if status == "stopped" => 33,
                        "code" if value.starts_with('E') || status == "error" => 91,
                        "exit" if value != "0" => 91,
                        "warnings" | "failed" if value != "0" => 33,
                        "cycles" | "errors" if value == "0" => 92,
                        _ => 37,
                    };
                    format!(
                        "{}{}",
                        Self::ansi(90, &format!("{key}=")),
                        Self::ansi(value_code, value)
                    )
                } else if status == "note" {
                    Self::ansi(90, content)
                } else {
                    Self::ansi(37, content)
                };
                format!(
                    "{}{}{}",
                    &part[..leading],
                    styled,
                    &part[part.len() - trailing..]
                )
            })
            .collect()
    }

    async fn write_line(&self, text: &str) {
        if self.preserves_ansi() {
            self.backend.write_line(text).await;
        } else {
            self.backend
                .write_line(console::strip_ansi_codes(text).as_ref())
                .await;
        }
    }

    async fn write_str(&self, text: &str) {
        if self.preserves_ansi() {
            self.backend.write_str(text).await;
        } else {
            self.backend
                .write_str(console::strip_ansi_codes(text).as_ref())
                .await;
        }
    }

    async fn print_prefix(&self, prefix: &str, msg: &str) {
        let wrapped = self.layout.wrap_lines(msg);
        let mut is_first = true;
        let frame = self
            .theme
            .frame_color
            .apply_to(SYMBOL_FRAME_BAR)
            .to_string();
        for line in wrapped {
            if is_first {
                self.write_line(&format!("{}  {}", prefix, line)).await;
                is_first = false;
            } else {
                self.write_line(&format!("{}  {}", frame, line)).await;
            }
        }
    }

    pub async fn header(&self, version: &str, mode: &str, os: &str, arch: &str, shell: &str) {
        let dim = console::Style::new().color256(244);
        let line1 = format!(
            "{} v{} · {} {}",
            dim.apply_to("evin:"),
            version,
            dim.apply_to("mode:"),
            mode
        );
        let line2 = format!(
            "{} {} ({}) · {} {}",
            dim.apply_to("system:"),
            os,
            arch,
            dim.apply_to("shell:"),
            shell
        );
        self.write_line(&line1).await;
        self.write_line(&format!("{}\n", line2)).await;
        self.backend.flush().await;
    }

    pub async fn workspace_header(&self, version: &str, workspace: &str) {
        let dim = console::Style::new().color256(244);
        self.write_line(&format!(
            "{} {} · {} {}",
            dim.apply_to("evin:"),
            version,
            dim.apply_to("workspace:"),
            workspace
        ))
        .await;
        self.write_line("").await;
        self.backend.flush().await;
    }

    pub async fn footer(&self, command: &str, flags: &[String]) {
        let dim = console::Style::new().color256(244);
        self.write_line("").await;
        self.write_line(&format!("{} {}", dim.apply_to("execution:"), command))
            .await;
        if !flags.is_empty() {
            self.write_line(&format!("{} {}", dim.apply_to("flags:"), flags.join(", ")))
                .await;
        }
        self.backend.flush().await;
    }

    pub async fn intro<T: Display>(&self, title: T) {
        let prefix = self.theme.frame_color.apply_to(SYMBOL_INTRO).to_string();
        self.print_prefix(&prefix, &title.to_string()).await;
        let frame = self
            .theme
            .frame_color
            .apply_to(SYMBOL_FRAME_BAR)
            .to_string();
        self.write_line(&frame).await;
        self.backend.flush().await;
    }

    pub async fn outro<T: Display>(&self, message: T) {
        let prefix = self.theme.frame_color.apply_to(SYMBOL_OUTRO).to_string();
        self.print_prefix(&prefix, &message.to_string()).await;
        self.backend.flush().await;
    }

    pub async fn outro_cancel<T: Display>(&self, message: T) {
        let prefix = self.theme.frame_color.apply_to(SYMBOL_OUTRO).to_string();
        self.print_prefix(
            &prefix,
            &self
                .theme
                .error_color
                .apply_to(message.to_string())
                .to_string(),
        )
        .await;
        self.backend.flush().await;
    }

    async fn emit(&self, symbol: &str, color: &console::Style, message: &str) {
        let prefix = color.apply_to(symbol).to_string();
        self.print_prefix(&prefix, message).await;
        self.bar().await;
    }

    pub async fn step<T: Display>(&self, message: T) {
        self.emit(SYMBOL_STEP, &self.theme.success_color, &message.to_string())
            .await;
    }

    pub async fn summary(&self, title: &str, items: &[String]) {
        for line in crate::render::summary_lines(self.layout, Mode::Normal, title, items) {
            self.write_line(&line).await;
        }
        self.backend.flush().await;
    }

    pub async fn info<T: Display>(&self, message: T) {
        self.emit(SYMBOL_INFO, &self.theme.info_color, &message.to_string())
            .await;
    }

    pub async fn warn<T: Display>(&self, message: T) {
        self.emit(SYMBOL_WARN, &self.theme.warn_color, &message.to_string())
            .await;
    }

    pub async fn error<T: Display>(&self, message: T) {
        self.emit(SYMBOL_ERROR, &self.theme.error_color, &message.to_string())
            .await;
    }

    pub async fn error_aborted_step<T: Display>(&self, message: T) {
        let dim_style = console::Style::new().color256(crate::constants::COLOR_DIM);
        let suffix = dim_style
            .apply_to(format!("{}  aborted", crate::constants::SYMBOL_SEQUENTIAL))
            .to_string();
        self.emit(
            SYMBOL_ERROR,
            &self.theme.error_color,
            &format!("{}  {}", message, suffix),
        )
        .await;
    }

    pub async fn success<T: Display>(&self, message: T) {
        self.emit(
            SYMBOL_SUCCESS,
            &self.theme.success_color,
            &message.to_string(),
        )
        .await;
    }

    pub async fn scope_event(
        &self,
        kind: &str,
        name: &str,
        marker: char,
        status: &str,
        detail: &str,
        nested: bool,
    ) {
        self.scope_event_inner(
            kind,
            name,
            marker,
            status,
            detail,
            nested,
            ScopeEventOptions {
                timestamp: true,
                indent_continuations: status == "info",
                single_line: false,
            },
        )
        .await;
    }

    pub async fn diagnostic_header(&self, name: &str, status: &str, detail: &str, nested: bool) {
        self.scope_event_inner(
            "task",
            name,
            '|',
            status,
            detail,
            nested,
            ScopeEventOptions {
                timestamp: false,
                indent_continuations: false,
                single_line: true,
            },
        )
        .await;
    }

    pub async fn diagnostic_note(&self, name: &str, detail: &str, nested: bool) {
        self.scope_event_inner(
            "task",
            name,
            '|',
            "note",
            detail,
            nested,
            ScopeEventOptions {
                timestamp: false,
                indent_continuations: true,
                single_line: false,
            },
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn scope_event_inner(
        &self,
        kind: &str,
        name: &str,
        marker: char,
        status: &str,
        detail: &str,
        nested: bool,
        options: ScopeEventOptions,
    ) {
        let field_width: usize = if nested { 20 } else { 22 };
        let max_scope_width = field_width.saturating_sub(1);
        let scope_capacity = max_scope_width
            .saturating_sub(console::measure_text_width(&format!("[{kind}:")))
            .saturating_sub(4);
        let scope_name =
            if console::measure_text_width(&format!("[{kind}:{name}]")) > max_scope_width {
                format!(
                    "{}...",
                    name.chars().take(scope_capacity).collect::<String>()
                )
            } else {
                name.to_string()
            };
        let scope = format!("[{kind}:{scope_name}]");
        let scope = if kind == "watch" {
            Self::ansi(95, &scope)
        } else if matches!(status, "live" | "ready") {
            Self::ansi(92, &scope)
        } else {
            Self::ansi(97, &scope)
        };
        let scope_width = console::measure_text_width(&scope);
        let scope_padding = " ".repeat(field_width.saturating_sub(scope_width));
        let marker = marker.to_string();
        let marker = match (marker.as_str(), status) {
            ("+", _) => Self::ansi(92, &marker),
            (">", _) => Self::ansi(32, &marker),
            ("~", "live" | "ready") => Self::ansi(92, &marker),
            ("~", "waiting") => Self::ansi(33, &marker),
            ("~", _) => self.theme.success_color.apply_to(marker).to_string(),
            ("!", _) => Self::ansi(91, &marker),
            ("?" | "-", _) => Self::ansi(33, &marker),
            ("^", _) => Self::ansi(95, &marker),
            ("\\", _) => Self::ansi(90, &marker),
            _ => self.theme.frame_color.apply_to(marker).to_string(),
        };
        let styled_status = Self::lifecycle_style(status);
        let status_padding = " ".repeat(9usize.saturating_sub(console::measure_text_width(status)));
        let prefix = if nested {
            let rail = self.theme.watch_color.apply_to("| ");
            format!("{rail}{marker} {scope}{scope_padding}{styled_status}{status_padding}")
        } else {
            format!("{marker} {scope}{scope_padding}{styled_status}{status_padding}")
        };
        let continuation_marker = self.theme.frame_color.apply_to("|");
        let continuation_prefix = if nested {
            let rail = self.theme.watch_color.apply_to("| ");
            format!(
                "{rail}{continuation_marker} {scope}{scope_padding}{styled_status}{status_padding}"
            )
        } else {
            format!("{continuation_marker} {scope}{scope_padding}{styled_status}{status_padding}")
        };
        let mut detail = if !options.timestamp || self.backend.is_terminal() {
            detail.to_string()
        } else {
            let timestamp = chrono::Local::now().format("%H:%M:%S");
            if detail.is_empty() {
                format!("timestamp={timestamp}")
            } else {
                format!("{detail} timestamp={timestamp}")
            }
        };
        if detail.contains("override_keys=[") {
            detail = detail.replace("\",\"", "\", \"");
        }
        // Scope lines are designed for the compact, dense terminal layout. A
        // conservative 76-column cap keeps this stable when a parent shell
        // reports a wider size than the visible terminal pane.
        let wrap_layout = Layout::with_width(self.layout.content_width().min(76));
        let wrapped = if options.single_line {
            vec![detail]
        } else {
            wrap_layout.wrap_with_margin_preserving_words(&detail, 30)
        };
        if let Some(first_line) = wrapped.first() {
            self.write_line(&format!(
                "{prefix}{}",
                Self::detail_style(first_line, status)
            ))
            .await;
            for line in wrapped.iter().skip(1) {
                if options.indent_continuations {
                    let body_prefix = self.scope_body_prefix(nested);
                    self.write_line(&format!(
                        "{body_prefix}{}",
                        Self::detail_style(line, status)
                    ))
                    .await;
                } else {
                    self.write_line(&format!(
                        "{continuation_prefix}{}",
                        Self::detail_style(line, status)
                    ))
                    .await;
                }
            }
        } else {
            self.write_line(&prefix).await;
        }
        self.backend.flush().await;
    }

    pub async fn scope_body(&self, detail: &str, nested: bool) {
        let prefix = self.scope_body_prefix(nested);
        let prefix_width = console::measure_text_width(&prefix);
        for line in self
            .layout
            .wrap_with_margin_preserving_words(detail, prefix_width)
        {
            self.write_line(&format!("{prefix}{line}")).await;
        }
        self.backend.flush().await;
    }

    fn scope_body_prefix(&self, nested: bool) -> String {
        let field_width: usize = if nested { 20 } else { 22 };
        let gutter = self.theme.frame_color.apply_to("|").to_string();
        if nested {
            let rail = self.theme.watch_color.apply_to("| ");
            format!("{rail}{gutter}{}", " ".repeat(field_width))
        } else {
            format!("{gutter} {}", " ".repeat(field_width + 1))
        }
    }

    pub async fn task_output(&self, line: &str, nested: bool) {
        if line.trim().is_empty() {
            return;
        }
        let rail = self.theme.frame_color.apply_to("|").to_string();
        let prefix = if nested { "|   |   " } else { "|   " };
        let wrapped = self
            .layout
            .wrap_with_margin_preserving_words(line, prefix.len());
        for line in wrapped {
            let body = line
                .split_inclusive(char::is_whitespace)
                .map(|part| {
                    let token = part.trim();
                    let path = token.trim_matches(|c: char| {
                        !c.is_alphanumeric() && !matches!(c, '/' | '.' | '_' | '-')
                    });
                    if token.len() == 8
                        && token.as_bytes().get(2) == Some(&b':')
                        && token.as_bytes().get(5) == Some(&b':')
                    {
                        let leading = part.len() - part.trim_start().len();
                        let trailing = part.len() - part.trim_end().len();
                        format!(
                            "{}{}{}",
                            &part[..leading],
                            Self::ansi(90, &part[leading..part.len() - trailing]),
                            &part[part.len() - trailing..]
                        )
                    } else if path.starts_with("/docs/")
                        || path.starts_with("/index.")
                        || path.starts_with("/var/")
                        || path.starts_with(".evin/")
                        || path.starts_with("apps/")
                        || path.starts_with("crates/")
                    {
                        let leading = part.len() - part.trim_start().len();
                        let trailing = part.len() - part.trim_end().len();
                        format!(
                            "{}{}{}",
                            &part[..leading],
                            Self::ansi_sequence("2;35", &part[leading..part.len() - trailing]),
                            &part[part.len() - trailing..]
                        )
                    } else {
                        Self::ansi(37, part)
                    }
                })
                .collect::<String>();
            self.write_line(&format!(
                "{rail}{}{body}",
                if nested { "   |   " } else { "   " }
            ))
            .await;
        }
        self.backend.flush().await;
    }

    pub async fn debug_continuation(&self, message: &str, nested: bool) {
        let rail = self.theme.frame_color.apply_to("|").to_string();
        let prefix = if nested {
            format!("{rail} {rail}")
        } else {
            rail
        };
        let padding = " ".repeat(24usize.saturating_sub(console::measure_text_width(&prefix)));
        for line in self.layout.wrap_with_margin(message, 24) {
            self.write_line(&format!("{prefix}{padding}{line}")).await;
        }
        self.backend.flush().await;
    }

    pub async fn debug(&self, messages: &[String]) {
        if messages.is_empty() {
            return;
        }
        let debug_sym = self.theme.info_color.apply_to(SYMBOL_DEBUG).to_string();
        let debug_text = self.theme.info_color.apply_to("debug").to_string();
        let dim_style = console::Style::new().color256(crate::constants::COLOR_DIM);

        if !self.backend.is_terminal() {
            for (index, msg) in messages.iter().enumerate() {
                let styled_line = dim_style.apply_to(msg).to_string();
                if index == 0 {
                    self.write_line(&format!("{}   {}  {}", debug_sym, debug_text, styled_line))
                        .await;
                } else {
                    let frame = self
                        .theme
                        .frame_color
                        .apply_to(SYMBOL_FRAME_BAR)
                        .to_string();
                    self.write_line(&format!("{}         {}", frame, styled_line))
                        .await;
                }
            }
            self.bar().await;
            return;
        }

        let mut first = true;
        for msg in messages {
            // Reserve the width occupied by `~   debug  `. Explicit wrapping
            // keeps every continuation inside the pipeline gutter.
            let wrapped = self.layout.wrap_with_margin(msg, 8);
            for line in wrapped {
                let styled_line = dim_style.apply_to(line).to_string();
                if first {
                    self.write_line(&format!("{}   {}  {}", debug_sym, debug_text, styled_line))
                        .await;
                    first = false;
                } else {
                    let frame = self
                        .theme
                        .frame_color
                        .apply_to(SYMBOL_FRAME_BAR)
                        .to_string();
                    self.write_line(&format!("{}         {}", frame, styled_line))
                        .await;
                }
            }
        }
        self.bar().await;
    }

    pub async fn remark<T: Display>(&self, message: T) {
        let prefix = self.theme.remark_color.apply_to(SYMBOL_REMARK).to_string();
        self.write_line(&format!("{}   {}", prefix, message)).await;
        self.bar().await;
    }

    pub async fn daemon_started(&self, name: &str, duration_str: &str) {
        let daemon_sym = self.theme.success_color.apply_to(SYMBOL_DAEMON).to_string();
        let arrow = self
            .theme
            .frame_color
            .apply_to(SYMBOL_SEQUENTIAL)
            .to_string();
        let dim = console::Style::new().color256(COLOR_DIM);
        self.write_line(&format!(
            "{} {} {}  {}  {}",
            daemon_sym,
            dim.apply_to("daemon -"),
            name,
            arrow,
            dim.apply_to(duration_str)
        ))
        .await;
        self.bar().await;
    }

    pub async fn daemon_status_line(&self, frame_symbol: &str, name: &str, elapsed_str: &str) {
        let sym = self.theme.success_color.apply_to(frame_symbol).to_string();
        let arrow = self
            .theme
            .frame_color
            .apply_to(SYMBOL_SEQUENTIAL)
            .to_string();
        let dim = console::Style::new().color256(COLOR_DIM);
        // The transient status is cleared as one terminal row. Keep the fixed
        // lifecycle vocabulary and duration visible, cropping only the task
        // description when the terminal is narrow.
        let reserved_width = 16 + console::measure_text_width(elapsed_str);
        let name = self.layout.fit_single_line(name, reserved_width);
        let prefix = if self.backend.is_terminal() {
            "\r\x1b[2K"
        } else {
            ""
        };
        self.write_str(&format!(
            "{}{} {} {}  {}  {}",
            prefix,
            sym,
            dim.apply_to("daemon -"),
            name,
            arrow,
            dim.apply_to(elapsed_str)
        ))
        .await;
        self.backend.flush().await;
    }

    pub async fn daemon_stopped(&self, name: &str, duration_str: &str, failed: bool) {
        let prefix = if failed {
            self.theme.error_color.apply_to(SYMBOL_ERROR).to_string()
        } else {
            self.theme
                .success_color
                .apply_to(SYMBOL_SUCCESS)
                .to_string()
        };
        let arrow = self
            .theme
            .frame_color
            .apply_to(SYMBOL_SEQUENTIAL)
            .to_string();
        let dim = console::Style::new().color256(COLOR_DIM);
        self.write_line(&format!(
            "{} {} {}  {}  {}",
            prefix,
            dim.apply_to("daemon -"),
            name,
            arrow,
            dim.apply_to(duration_str)
        ))
        .await;
        self.bar().await;
    }

    pub async fn reloading(&self, name: &str, duration_str: &str) {
        let symbol = self
            .theme
            .success_color
            .apply_to(SYMBOL_SPINNER_RUNNING_2)
            .to_string();
        let arrow = self
            .theme
            .frame_color
            .apply_to(SYMBOL_SEQUENTIAL)
            .to_string();
        let dim = console::Style::new().color256(COLOR_DIM);
        self.write_line(&format!(
            "{} {} {}  {}  {}",
            symbol,
            dim.apply_to("reload -"),
            name,
            arrow,
            dim.apply_to(duration_str)
        ))
        .await;
        self.bar().await;
    }

    pub async fn bar(&self) {
        let frame = self
            .theme
            .frame_color
            .apply_to(SYMBOL_FRAME_BAR)
            .to_string();
        self.write_line(&frame).await;
        self.backend.flush().await;
    }

    pub async fn fenced(
        &self,
        title: &str,
        lines: &[String],
        is_error: bool,
        command: Option<&str>,
    ) {
        for line in self.fenced_lines(title, lines, is_error, command) {
            self.write_line(&line).await;
        }
        self.backend.flush().await;
    }

    pub(crate) fn fenced_lines(
        &self,
        title: &str,
        lines: &[String],
        is_error: bool,
        command: Option<&str>,
    ) -> Vec<String> {
        crate::render::fenced_lines(
            self.layout,
            &self.theme,
            title,
            lines,
            is_error.then_some(evin_diagnostic::Severity::Error),
            command,
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct RecordingBackend {
        lines: Mutex<Vec<String>>,
        terminal: bool,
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
        async fn clear_previous_lines(&self, _lines: usize) {}
        fn is_terminal(&self) -> bool {
            self.terminal
        }
        async fn flush(&self) {}
    }

    #[tokio::test]
    async fn lifecycle_statuses_keep_column_alignment_for_long_scopes() {
        let backend = Arc::new(RecordingBackend::default());
        let logger = Logger::new(Layout::current(), backend.clone());
        logger
            .scope_event("task", "lint", '+', "ok", "", false)
            .await;
        logger
            .scope_event(
                "task",
                "a-very-long-documentation-task-name",
                '+',
                "ok",
                "",
                false,
            )
            .await;
        logger
            .scope_event("attempt", "01", '>', "started", "", true)
            .await;

        let lines = backend.lines.lock().unwrap();
        let plain = lines
            .iter()
            .map(|line| console::strip_ansi_codes(line))
            .collect::<Vec<_>>();
        let column = |line: &str, text: &str| {
            let byte_index = line.find(text).unwrap();
            console::measure_text_width(&line[..byte_index])
        };
        assert_eq!(column(&plain[0], "ok"), 24);
        assert_eq!(column(&plain[1], "ok"), 24);
        assert_eq!(column(&plain[2], "started"), 24);
        assert_eq!(plain[1].chars().nth(23), Some(' '));
    }

    #[tokio::test]
    async fn wrapped_scope_details_continue_under_the_pipe_rail() {
        let backend = Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::with_width(48), backend.clone());
        logger
            .scope_event(
                "task",
                "docs:build",
                '|',
                "info",
                "override_keys=[\"exclude\",\"include\",\"latest_version\",\"out\",\"source_dir\",\"strict_filenames\",\"versions\"]",
                false,
            )
            .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.len() > 1, "{lines:?}");
        for (index, line) in lines.iter().enumerate() {
            let plain = console::strip_ansi_codes(line);
            if index == 0 {
                assert!(plain.starts_with("| [task:docs:build]"), "{plain}");
                assert!(plain.contains("info"), "{plain}");
            } else {
                assert!(plain.starts_with("|                        "), "{plain}");
                assert!(!plain.contains("[task:docs:build]"), "{plain}");
            }
        }
    }

    #[tokio::test]
    async fn debug_metadata_wraps_at_token_boundaries_on_eighty_column_terminals() {
        let backend = Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::with_width(80), backend.clone());
        let detail = "[E_102] workspace_root=. current_cwd=. config_origin=.evin/workspace.flow write_permissions=writable redacted_secrets_count=0";
        logger
            .scope_event("task", "resolve", '|', "info", detail, false)
            .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.len() > 1, "{lines:?}");
        let plain = lines
            .iter()
            .map(|line| console::strip_ansi_codes(line))
            .collect::<Vec<_>>();
        assert!(
            plain[0].contains("write_permissions=writable")
                || plain[1..]
                    .iter()
                    .any(|line| line.contains("write_permissions=writable"))
        );
        assert!(
            plain[0].contains("redacted_secrets_count=0")
                || plain[1..]
                    .iter()
                    .any(|line| line.contains("redacted_secrets_count=0"))
        );
        assert!(
            plain
                .iter()
                .skip(1)
                .all(|line| line.starts_with("|                        "))
        );
        assert!(
            plain
                .iter()
                .all(|line| console::measure_text_width(line) <= 80)
        );
    }

    #[tokio::test]
    async fn diagnostic_scope_body_wraps_at_words_under_the_open_scope() {
        let backend = Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::with_width(48), backend.clone());
        logger
            .scope_body(
                "unknown field `descrption`, expected one of `description`, `stage`, `needs`, `steps`",
                false,
            )
            .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.len() > 1, "{lines:?}");
        let plain = lines
            .iter()
            .map(|line| console::strip_ansi_codes(line))
            .collect::<Vec<_>>();
        assert!(
            plain
                .iter()
                .all(|line| line.starts_with("|                       "))
        );
        let joined = plain.join(" ");
        for word in ["unknown", "descrption", "description", "needs"] {
            assert!(joined.contains(word), "{joined}");
        }
        assert!(
            !plain.iter().any(|line| line.ends_with("expec")),
            "{plain:?}"
        );
    }

    #[tokio::test]
    async fn debug_wraps_long_and_multiline_messages_inside_the_pipeline_gutter() {
        let backend = std::sync::Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::with_width(48), backend.clone());
        logger
            .debug(&[format!(
                "[E_102] workspace_root=. config_origin={}\nwrite_permissions=writable",
                ".evin/a-very-long-configuration-directory/workspace.flow"
            )])
            .await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.len() > 3);
        assert!(lines[0].contains("debug"));
        assert!(
            lines[1..lines.len() - 1]
                .iter()
                .all(|line| console::strip_ansi_codes(line).starts_with("│         "))
        );
        assert!(
            lines
                .iter()
                .all(|line| console::measure_text_width(line) <= 48)
        );
    }

    #[tokio::test]
    async fn non_terminal_debug_keeps_each_record_on_one_physical_line() {
        let backend = std::sync::Arc::new(RecordingBackend::default());
        let logger = Logger::new(Layout::with_width(32), backend.clone());
        let record =
            "[E_102] workspace_root=. config_origin=.evin/a-very-long-directory/workspace.flow";
        logger.debug(&[record.to_string()]).await;

        let lines = backend.lines.lock().unwrap();
        assert_eq!(lines.len(), 2);
        assert!(console::strip_ansi_codes(&lines[0]).contains(record));
        assert!(lines.iter().all(|line| !line.contains('\u{1b}')));
    }

    #[tokio::test]
    async fn daemon_status_crops_long_descriptions_to_one_terminal_row() {
        let backend = std::sync::Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::with_width(48), backend.clone());

        logger
            .daemon_status_line(
                "◆",
                "Serve an exceptionally long live-reloading documentation development server",
                "12.4s",
            )
            .await;

        let lines = backend.lines.lock().unwrap();
        assert_eq!(lines.len(), 1);
        let visible_line = lines[0].trim_start_matches("\r\x1b[2K");
        assert!(console::strip_ansi_codes(visible_line).contains("daemon -"));
        assert!(console::strip_ansi_codes(visible_line).contains("12.4s"));
        assert!(console::strip_ansi_codes(visible_line).contains('…'));
        assert!(console::measure_text_width(visible_line) <= 48);
    }

    #[tokio::test]
    async fn daemon_status_line_atomically_resets_and_clears_each_frame() {
        let backend = std::sync::Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger = Logger::new(Layout::default(), backend.clone());

        logger.daemon_status_line("◇", "cargo check", "0.1s").await;
        logger.daemon_status_line("◆", "cargo check", "0.2s").await;
        logger.daemon_status_line("◇", "cargo check", "0.3s").await;

        let lines = backend.lines.lock().unwrap();
        assert_eq!(lines.len(), 3);
        for line in lines.iter() {
            assert!(
                line.starts_with("\r\x1b[2K"),
                "Each frame must atomically start with carriage return and line clear escape sequence"
            );
        }
    }
}
