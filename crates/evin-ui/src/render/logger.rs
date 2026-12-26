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
    blank_scope: bool,
}

pub struct Logger {
    layout: Layout,
    theme: Theme,
    backend: std::sync::Arc<dyn OutputBackend>,
    color_override: Option<bool>,
}

impl Logger {
    pub fn new(layout: Layout, backend: std::sync::Arc<dyn OutputBackend>) -> Self {
        Self {
            layout,
            theme: Theme::default(),
            backend,
            color_override: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_color_override(mut self, enabled: bool) -> Self {
        self.color_override = Some(enabled);
        self
    }

    fn color_enabled(&self) -> bool {
        self.color_override
            .unwrap_or_else(|| ansi::ansi_enabled(self.backend.is_terminal()))
    }

    fn preserves_ansi(&self) -> bool {
        self.color_enabled()
    }

    fn paint(&self, codes: &str, value: &str) -> String {
        ansi::paint(self.color_enabled(), codes, value)
    }

    fn lifecycle_style(&self, kind: &str, status: &str) -> String {
        let codes = match status {
            "started" | "watching" => ansi::SGR_TEXT,
            "ok" if kind == "run" => ansi::SGR_GREEN_HI,
            "ok" => ansi::SGR_GREEN,
            "ready" | "live" => ansi::SGR_GREEN_HI,
            "change" => ansi::SGR_PURPLE_HI,
            "stopped" | "waiting" | "warn" | "skipped" => ansi::SGR_AMBER,
            "failed" | "error" => ansi::SGR_RED_HI,
            "critical" => ansi::SGR_CRITICAL,
            "info" => ansi::SGR_CYAN,
            "note" => ansi::SGR_DIM,
            _ => ansi::SGR_TEXT,
        };
        self.paint(codes, status)
    }

    fn detail_style(&self, detail: &str, status: &str) -> String {
        if status == "note" {
            return self.paint(ansi::SGR_DIM, detail);
        }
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
                let styled = if content == "$"
                    || content.starts_with("[E_")
                    || content.starts_with("[W_")
                {
                    self.paint(ansi::SGR_DIM, content)
                } else if let Some((key, value)) = content.split_once('=') {
                    let value_codes = match key {
                        "timestamp" => ansi::SGR_DIM,
                        "url" => ansi::SGR_GREEN_HI,
                        "cycles" | "errors" | "warnings" if value == "0" => ansi::SGR_GREEN_HI,
                        "passed" => ansi::SGR_GREEN,
                        "routes" if value == "valid" => ansi::SGR_GREEN,
                        "recovered" if value == "true" => ansi::SGR_GREEN_HI,
                        "files" => ansi::SGR_PURPLE_HI,
                        "path" | "paths" | "source" | "source_dir" | "location" | "cwd"
                        | "workspace_root" | "uses" => ansi::SGR_PURPLE,
                        "reason" | "signal"
                            if matches!(status, "stopped" | "skipped" | "waiting") =>
                        {
                            ansi::SGR_AMBER
                        }
                        "status" if value == "awaiting_fix" => ansi::SGR_AMBER,
                        "warnings" if value != "0" => ansi::SGR_AMBER,
                        "code" if value.starts_with("W_") || status == "warn" => ansi::SGR_AMBER,
                        "code"
                            if value.starts_with("E_")
                                || matches!(status, "error" | "critical" | "failed") =>
                        {
                            ansi::SGR_RED_HI
                        }
                        "failed" | "exit" if value != "0" => ansi::SGR_RED_HI,
                        _ => ansi::SGR_TEXT,
                    };
                    format!(
                        "{}{}",
                        self.paint(ansi::SGR_DIM, &format!("{key}=")),
                        self.paint(value_codes, value)
                    )
                } else {
                    self.paint(ansi::SGR_TEXT, content)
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
                blank_scope: false,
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
                blank_scope: false,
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
                blank_scope: true,
            },
        )
        .await;
    }

    pub async fn interrupt_line(&self, message: &str) {
        let rendered = if let Some(rest) = message.strip_prefix("^C") {
            format!(
                "{}{}",
                self.paint(ansi::SGR_AMBER, "^C"),
                self.paint(ansi::SGR_TEXT, rest)
            )
        } else {
            self.paint(ansi::SGR_AMBER, message)
        };
        self.write_line(&rendered).await;
        self.backend.flush().await;
    }

    pub async fn blank_line(&self) {
        self.write_line("").await;
        self.backend.flush().await;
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
        let (styled_scope, scope_padding) = if options.blank_scope {
            (String::new(), " ".repeat(field_width))
        } else {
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
            let plain_scope = format!("[{kind}:{scope_name}]");
            let scope_width = console::measure_text_width(&plain_scope);
            let scope_codes = if kind == "watch" {
                ansi::SGR_PURPLE_HI
            } else if matches!(status, "live" | "ready") {
                ansi::SGR_GREEN_HI
            } else {
                ansi::SGR_SCOPE
            };
            (
                self.paint(scope_codes, &plain_scope),
                " ".repeat(field_width.saturating_sub(scope_width)),
            )
        };
        let marker_plain = marker.to_string();
        let marker_codes = match (marker_plain.as_str(), status) {
            ("+", _) => ansi::SGR_GREEN_HI,
            (">", _) => ansi::SGR_GREEN,
            ("~", "waiting") => ansi::SGR_AMBER,
            ("~", _) => ansi::SGR_GREEN_HI,
            ("!", _) => ansi::SGR_RED_HI,
            ("?" | "-", _) => ansi::SGR_AMBER,
            ("^", _) => ansi::SGR_PURPLE_HI,
            ("\\", _) => ansi::SGR_DIM,
            _ => ansi::SGR_DIM,
        };
        let styled_marker = self.paint(marker_codes, &marker_plain);
        let status_width = console::measure_text_width(status);
        let styled_status = self.lifecycle_style(kind, status);
        let status_padding = " ".repeat(9usize.saturating_sub(status_width));
        let watch_rail = format!("{} ", self.paint(ansi::SGR_PURPLE, "|"));
        let prefix = if nested {
            format!(
                "{watch_rail}{styled_marker} {styled_scope}{scope_padding}{styled_status}{status_padding}"
            )
        } else {
            format!("{styled_marker} {styled_scope}{scope_padding}{styled_status}{status_padding}")
        };
        let continuation_marker = self.paint(ansi::SGR_DIM, "|");
        let continuation_prefix = if nested {
            format!(
                "{watch_rail}{continuation_marker} {styled_scope}{scope_padding}{styled_status}{status_padding}"
            )
        } else {
            format!(
                "{continuation_marker} {styled_scope}{scope_padding}{styled_status}{status_padding}"
            )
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
                self.detail_style(first_line, status)
            ))
            .await;
            for line in wrapped.iter().skip(1) {
                if options.indent_continuations {
                    let body_prefix = self.scope_body_prefix(nested);
                    self.write_line(&format!("{body_prefix}{}", self.detail_style(line, status)))
                        .await;
                } else {
                    self.write_line(&format!(
                        "{continuation_prefix}{}",
                        self.detail_style(line, status)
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
            self.write_line(&format!("{prefix}{}", self.paint(ansi::SGR_TEXT, &line)))
                .await;
        }
        self.backend.flush().await;
    }

    fn scope_body_prefix(&self, nested: bool) -> String {
        let gutter = self.paint(ansi::SGR_DIM, "|");
        if nested {
            let rail = self.paint(ansi::SGR_PURPLE, "|");
            format!("{rail} {gutter}{}", " ".repeat(21))
        } else {
            format!("{gutter}{}", " ".repeat(23))
        }
    }

    pub async fn task_output(&self, line: &str, nested: bool) {
        if line.trim().is_empty() {
            return;
        }
        let rail_prefix = if nested {
            format!(
                "{}   {}   ",
                self.paint(ansi::SGR_PURPLE, "|"),
                self.paint(ansi::SGR_DIM, "|")
            )
        } else {
            format!("{}   ", self.paint(ansi::SGR_DIM, "|"))
        };
        let plain_prefix_width = if nested { 8 } else { 4 };
        if line.contains('\x1b') {
            self.write_line(&format!("{rail_prefix}{line}")).await;
            self.backend.flush().await;
            return;
        }
        let wrapped = self
            .layout
            .wrap_with_margin_preserving_words(line, plain_prefix_width);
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
                            self.paint(ansi::SGR_DIM, &part[leading..part.len() - trailing]),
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
                            self.paint(ansi::SGR_PURPLE, &part[leading..part.len() - trailing]),
                            &part[part.len() - trailing..]
                        )
                    } else {
                        self.paint(ansi::SGR_TEXT, part)
                    }
                })
                .collect::<String>();
            self.write_line(&format!("{rail_prefix}{body}")).await;
        }
        self.backend.flush().await;
    }

    pub async fn debug_continuation(&self, message: &str, nested: bool) {
        let prefix = if nested {
            format!(
                "{} {}",
                self.paint(ansi::SGR_PURPLE, "|"),
                self.paint(ansi::SGR_DIM, "|")
            )
        } else {
            self.paint(ansi::SGR_DIM, "|")
        };
        let padding = " ".repeat(24usize.saturating_sub(console::measure_text_width(&prefix)));
        for line in self.layout.wrap_with_margin(message, 24) {
            self.write_line(&format!(
                "{prefix}{padding}{}",
                self.detail_style(&line, "info")
            ))
            .await;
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
        let body = format!(
            "{} {} {}  {}  {}",
            sym,
            dim.apply_to("daemon -"),
            name,
            arrow,
            dim.apply_to(elapsed_str)
        );
        let body = if self.preserves_ansi() {
            body
        } else {
            console::strip_ansi_codes(&body).into_owned()
        };
        self.backend.write_str(&format!("{prefix}{body}")).await;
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
                assert!(plain.starts_with("|                       "), "{plain}");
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
                .all(|line| line.starts_with("|                       "))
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

    #[tokio::test]
    async fn linear_output_uses_strict_ansi_16_color_tokens() {
        let backend = Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger =
            Logger::new(Layout::with_width(100), backend.clone()).with_color_override(true);

        logger
            .scope_event("task", "build", '+', "ok", "passed=12 elapsed=1.2s", false)
            .await;
        logger
            .scope_event(
                "run",
                "verify",
                '\\',
                "ok",
                "tasks=1/1 warnings=0 elapsed=1.2s",
                false,
            )
            .await;
        logger
            .scope_event(
                "watch",
                "site:preview",
                '^',
                "change",
                "files=2 path=docs/book",
                false,
            )
            .await;
        logger
            .scope_event(
                "task",
                "lint",
                '|',
                "warn",
                "code=W_701 deprecated field",
                false,
            )
            .await;
        logger
            .diagnostic_note("lint", "rename 'on.hook' -> 'on.hooks'", false)
            .await;
        logger
            .scope_event(
                "run",
                "deploy",
                '\\',
                "failed",
                "code=E_501 failed=1 exit=1",
                false,
            )
            .await;
        logger
            .interrupt_line("^C interrupt received · shutting down server")
            .await;
        logger
            .task_output("built apps/everyinit/src/index.astro", true)
            .await;

        let lines = backend.lines.lock().unwrap();
        // No 256-color escapes in linear output
        assert!(
            lines.iter().all(|line| !line.contains("\x1b[38;5;")),
            "found 256-color leak: {lines:?}"
        );
        // Task ok uses standard green (32), run closing ok uses bright green (92)
        assert!(lines[0].contains("\x1b[92m+\x1b[0m"));
        assert!(lines[0].contains("\x1b[32mok\x1b[0m"));
        assert!(lines[0].contains("\x1b[90mpassed=\x1b[0m\x1b[32m12\x1b[0m"));
        assert!(lines[1].contains("\x1b[90m\\\x1b[0m"));
        assert!(lines[1].contains("\x1b[92mok\x1b[0m"));
        assert!(lines[1].contains("\x1b[90mwarnings=\x1b[0m\x1b[92m0\x1b[0m"));
        // Watch change uses bright purple for files= and purple for path=
        assert!(lines[2].contains("\x1b[95m^\x1b[0m"));
        assert!(lines[2].contains("\x1b[95m[watch:site:preview]\x1b[0m"));
        assert!(lines[2].contains("\x1b[90mfiles=\x1b[0m\x1b[95m2\x1b[0m"));
        assert!(lines[2].contains("\x1b[90mpath=\x1b[0m\x1b[35mdocs/book\x1b[0m"));
        // Warning code=W_701 is amber
        assert!(lines[3].contains("\x1b[90mcode=\x1b[0m\x1b[33mW_701\x1b[0m"));
        // Attached note leaves scope blank and aligns note at column 25 in dim gray
        let plain_note = console::strip_ansi_codes(&lines[4]);
        assert!(!plain_note.contains("[task:lint]"), "{plain_note}");
        assert_eq!(plain_note.find("note"), Some(24), "{plain_note}");
        assert!(lines[4].contains("\x1b[90mnote\x1b[0m"));
        // Failed run uses red_hi for code=, failed=, exit=
        assert!(lines[5].contains("\x1b[90mcode=\x1b[0m\x1b[91mE_501\x1b[0m"));
        assert!(lines[5].contains("\x1b[90mfailed=\x1b[0m\x1b[91m1\x1b[0m"));
        assert!(lines[5].contains("\x1b[90mexit=\x1b[0m\x1b[91m1\x1b[0m"));
        // ^C interrupt renders flush at col 1 in amber without a rail
        assert!(lines[6].starts_with("\x1b[33m^C\x1b[0m"));
        assert!(!console::strip_ansi_codes(&lines[6]).starts_with('|'));
        // Nested task output uses purple outer rail and dim inner rail
        assert!(lines[7].starts_with("\x1b[35m|\x1b[0m   \x1b[90m|\x1b[0m   "));
        assert!(lines[7].contains("\x1b[35mapps/everyinit/src/index.astro\x1b[0m"));
    }

    #[tokio::test]
    async fn disabled_color_strips_child_ansi_and_emits_zero_escapes() {
        let backend = Arc::new(RecordingBackend {
            terminal: true,
            ..Default::default()
        });
        let logger =
            Logger::new(Layout::with_width(80), backend.clone()).with_color_override(false);

        logger
            .scope_event("task", "build", '>', "started", "$ cargo build", false)
            .await;
        logger
            .task_output("\x1b[32mCompiling\x1b[0m evin v0.3.5", false)
            .await;
        logger.scope_body("details aligned at col 25", true).await;

        let lines = backend.lines.lock().unwrap();
        assert!(lines.iter().all(|line| !line.contains('\x1b')), "{lines:?}");
        assert_eq!(lines[1], "|   Compiling evin v0.3.5");
        assert_eq!(lines[2].find("details"), Some(24), "{:?}", lines[2]);
    }
}
