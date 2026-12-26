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

use std::ffi::OsStr;

/// Standard ANSI 16-color SGR codes for Evin's linear output hierarchy.
pub(crate) const SGR_DIM: &str = "90";
pub(crate) const SGR_TEXT: &str = "37";
pub(crate) const SGR_SCOPE: &str = "97";
pub(crate) const SGR_GREEN: &str = "32";
pub(crate) const SGR_GREEN_HI: &str = "92";
pub(crate) const SGR_CYAN: &str = "36";
pub(crate) const SGR_PURPLE: &str = "35";
pub(crate) const SGR_PURPLE_HI: &str = "95";
pub(crate) const SGR_AMBER: &str = "33";
pub(crate) const SGR_RED_HI: &str = "91";
pub(crate) const SGR_CRITICAL: &str = "1;91";

/// Returns whether ANSI 16-color SGR sequences may be emitted for a given output
/// backend. Non-empty `NO_COLOR` or `TERM=dumb` always disables ANSI output,
/// even on interactive terminals or tape recordings.
pub(crate) fn ansi_enabled(is_terminal: bool) -> bool {
    ansi_enabled_with_env(
        is_terminal,
        std::env::var_os("NO_COLOR").as_deref(),
        std::env::var_os("TERM").as_deref(),
        std::env::var_os("EVIN_TAPE").as_deref(),
    )
}

pub(crate) fn ansi_enabled_with_env(
    is_terminal: bool,
    no_color: Option<&OsStr>,
    term: Option<&OsStr>,
    evin_tape: Option<&OsStr>,
) -> bool {
    if no_color.is_some_and(|value| !value.is_empty()) {
        return false;
    }
    if evin_tape.is_some() {
        return true;
    }
    if term.is_some_and(|value| value == OsStr::new("dumb")) {
        return false;
    }
    is_terminal
}

pub(crate) fn paint(enabled: bool, codes: &str, value: &str) -> String {
    if enabled && !value.is_empty() {
        format!("\x1b[{codes}m{value}\x1b[0m")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_and_dumb_term_always_disable_ansi() {
        assert!(ansi_enabled_with_env(
            true,
            None,
            Some(OsStr::new("xterm-256color")),
            None
        ));
        assert!(ansi_enabled_with_env(
            true,
            Some(OsStr::new("")),
            None,
            None
        ));
        assert!(!ansi_enabled_with_env(
            true,
            Some(OsStr::new("1")),
            None,
            None
        ));
        assert!(!ansi_enabled_with_env(
            true,
            Some(OsStr::new("1")),
            None,
            Some(OsStr::new("1"))
        ));
        assert!(!ansi_enabled_with_env(
            true,
            None,
            Some(OsStr::new("dumb")),
            None
        ));
        assert!(!ansi_enabled_with_env(false, None, None, None));
        assert!(ansi_enabled_with_env(
            false,
            None,
            Some(OsStr::new("dumb")),
            Some(OsStr::new("1"))
        ));
    }

    #[test]
    fn paint_emits_zero_escape_bytes_when_disabled() {
        assert_eq!(paint(false, SGR_GREEN_HI, "ok"), "ok");
        assert_eq!(paint(true, SGR_GREEN_HI, "ok"), "\x1b[92mok\x1b[0m");
        assert_eq!(
            paint(true, SGR_CRITICAL, "critical"),
            "\x1b[1;91mcritical\x1b[0m"
        );
        assert_eq!(paint(true, SGR_DIM, ""), "");
    }
}
