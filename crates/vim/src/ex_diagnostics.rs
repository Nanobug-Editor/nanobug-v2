//! Parse and complete Nanobug's diagnostic snapshot export command.

use super::{Action, Vim};
use nanobug_plugin_sdk::DiagnosticSeverity;

/// Options for copying the latest plugin diagnostics into a navigation list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagnosticExport {
    /// Use the source window's location list, or the project's Quickfix list when false.
    pub location: bool,
    /// Focus the result window after replacing its contents when results are available.
    pub open: bool,
    /// Restrict the snapshot to one severity when supplied.
    pub severity: Option<DiagnosticSeverity>,
    /// Identify a named snapshot, updating an earlier Quickfix list with the same title.
    pub title: Option<String>,
}

impl Vim {
    /// Keep bare :diagnose requesting fresh diagnostics; arguments export a stored snapshot.
    pub(super) fn diagnose_command(&mut self, args: &str) -> Action {
        let args = args.trim();
        if args.is_empty() {
            return Action::PluginDiagnose;
        }
        if let Some(export) = parse_export(args) {
            return Action::ExportDiagnostics(export);
        }
        self.publish_ex_message(
            &nanobug_i18n::format("editor.invalid_ex_argument", &[("argument", &args)]),
            true,
        );
        Action::None
    }
}

/// Validate the destination and unique named options before dispatching any list mutation.
fn parse_export(args: &str) -> Option<DiagnosticExport> {
    let (target, mut rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let location = match target {
        "quickfix" => false,
        "location" => true,
        _ => return None,
    };
    let mut open = None;
    let mut severity = None;
    let mut title = None;
    while !rest.trim_start().is_empty() {
        let (key, value, tail) = read_option(rest.trim_start())?;
        match key {
            "open" if open.is_none() => open = Some(value.parse().ok()?),
            "severity" if severity.is_none() => {
                severity = Some(match value.as_str() {
                    "error" => DiagnosticSeverity::Error,
                    "warning" => DiagnosticSeverity::Warning,
                    "info" => DiagnosticSeverity::Information,
                    "hint" => DiagnosticSeverity::Hint,
                    _ => return None,
                });
            }
            "title" if title.is_none() => title = Some(value),
            _ => return None,
        }
        rest = tail;
    }
    Some(DiagnosticExport {
        location,
        open: open.unwrap_or(true),
        severity,
        title,
    })
}

/// Read one key=value option with Ex quoting, retaining whitespace in the completion tail.
fn read_option(text: &str) -> Option<(&str, String, &str)> {
    let (key, value) = text.split_once('=')?;
    if key.is_empty() || key.contains(char::is_whitespace) {
        return None;
    }
    let mut chars = value.chars();
    let first = chars.next()?;
    if !matches!(first, '\'' | '"') {
        let end = value.find(char::is_whitespace).unwrap_or(value.len());
        return (end > 0).then(|| (key, value[..end].into(), &value[end..]));
    }
    let mut decoded = String::new();
    while let Some(ch) = chars.next() {
        if ch == first {
            if first == '\'' && chars.as_str().starts_with('\'') {
                chars.next();
                decoded.push('\'');
                continue;
            }
            let tail = chars.as_str();
            return (tail.is_empty() || tail.starts_with(char::is_whitespace))
                .then_some((key, decoded, tail));
        }
        decoded.push(if ch == '\\' && first == '"' {
            match chars.next()? {
                c @ ('\'' | '"' | '\\') => c,
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                _ => return None,
            }
        } else {
            ch
        });
    }
    None
}

/// Complete a destination or unused option, preserving titles containing spaces and Unicode.
pub(super) fn completion<'a>(name: &str, args: &'a str) -> Option<(&'a str, Vec<String>)> {
    if name != "diagnose" {
        return None;
    }
    let Some((target, tail)) = args.split_once(char::is_whitespace) else {
        return Some((
            args,
            ["quickfix", "location"]
                .into_iter()
                .filter(|word| word.starts_with(args))
                .map(str::to_owned)
                .collect(),
        ));
    };
    if !matches!(target, "quickfix" | "location") {
        return Some((args, Vec::new()));
    }
    let mut prefix = tail.trim_start();
    let mut used = Vec::new();
    while let Some((key, _, tail)) = read_option(prefix) {
        if tail.is_empty() {
            break;
        }
        used.push(key);
        prefix = tail.trim_start();
    }
    Some((
        prefix,
        [
            "open=true",
            "open=false",
            "severity=error",
            "severity=warning",
            "severity=info",
            "severity=hint",
            "title=",
        ]
        .into_iter()
        .filter(|word| word.starts_with(prefix) && !used.contains(&word.split_once('=').unwrap().0))
        .map(str::to_owned)
        .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Register;
    use nanobug_document::Document;

    /// Exercise export defaults and quoted titles through the actual Ex dispatcher.
    #[test]
    fn diagnose_exports_preserve_scope_and_options() {
        let mut vim = Vim::new(Document::new("demo"));
        let mut register = Register::default();
        assert_eq!(
            vim.execute_ex_line(":diagnose", &mut register),
            Action::PluginDiagnose
        );
        for (target, location) in [("quickfix", false), ("location", true)] {
            assert_eq!(
                vim.execute_ex_line(&format!(":diagnose {target}"), &mut register),
                Action::ExportDiagnostics(DiagnosticExport {
                    location,
                    open: true,
                    severity: None,
                    title: None,
                })
            );
            for (name, severity) in [
                ("error", DiagnosticSeverity::Error),
                ("warning", DiagnosticSeverity::Warning),
                ("info", DiagnosticSeverity::Information),
                ("hint", DiagnosticSeverity::Hint),
            ] {
                let command = format!(
                    r#":diagnose {target} title="诊断, errors; | \"Rust\" \\" open=false severity={name}"#
                );
                assert_eq!(
                    vim.execute_ex_line(&command, &mut register),
                    Action::ExportDiagnostics(DiagnosticExport {
                        location,
                        open: false,
                        severity: Some(severity),
                        title: Some("诊断, errors; | \"Rust\" \\".into()),
                    })
                );
                assert!(!vim.ex_failed());
            }
        }
        let command = "diagnose quickfix title='Rust''s 错误 | C:\\src'";
        assert_eq!(Vim::ex_statements(command).collect::<Vec<_>>(), [command]);
        assert!(matches!(
            vim.execute_ex_line(command, &mut register),
            Action::ExportDiagnostics(DiagnosticExport { title: Some(title), .. })
                if title == "Rust's 错误 | C:\\src"
        ));
    }

    /// Reject malformed or duplicate options instead of silently exporting a different list.
    #[test]
    fn diagnose_rejects_invalid_arguments_without_exporting() {
        let mut vim = Vim::new(Document::new("demo"));
        let mut register = Register::default();
        for args in [
            "unknown",
            "quickfix extra",
            "quickfix open=yes",
            "location severity=1",
            "quickfix severity=vim.diagnostic.severity.ERROR",
            "quickfix unknown=true",
            "quickfix open=false open=true",
            "location severity=error severity=warning",
            "quickfix title=a title=b",
            "quickfix title=",
            "quickfix title='unfinished",
            "quickfix title='closed'trailing",
            "quickfix title=\"bad\\escape\"",
        ] {
            assert_eq!(
                vim.execute_ex_line(&format!("diagnose {args}"), &mut register),
                Action::None,
                "{args}"
            );
            assert!(vim.ex_failed(), "{args}");
        }
    }

    /// Removed compatibility names must no longer dispatch or appear in command completion.
    #[test]
    fn removed_diagnostic_and_shada_commands_are_unknown() {
        let mut vim = Vim::new(Document::new("demo"));
        let mut register = Register::default();
        for command in [
            "wshada",
            "wsh",
            "rshada",
            "rsh",
            "Trouble diagnostics toggle",
            "lua vim.diagnostic.setqflist()",
            "lua vim.diagnostic.setloclist()",
            "lua vim.diagnostic.enable(false)",
            "lua vim.diagnostic.open_float()",
            "lua vim.diagnostic.jump({count=1})",
        ] {
            assert_eq!(
                vim.execute_ex_line(command, &mut register),
                Action::None,
                "{command}"
            );
            assert!(vim.ex_failed(), "{command}");
            assert!(
                vim.command_candidates(command, &register).is_none(),
                "{command}"
            );
        }
        let (_, candidates) = vim.command_candidates("", &register).unwrap();
        for removed in ["wshada", "rshada", "Trouble", "lua"] {
            assert!(!candidates.iter().any(|candidate| candidate == removed));
        }
        for retained in [
            "diagnose",
            "lsp",
            "checkhealth",
            "restart",
            "wviminfo",
            "rviminfo",
        ] {
            assert!(candidates.iter().any(|candidate| candidate == retained));
        }
        assert!(matches!(
            vim.execute_ex_line("lsp restart", &mut register),
            Action::LanguageServer { .. }
        ));
        assert_eq!(
            vim.execute_ex_line("checkhealth", &mut register),
            Action::CheckHealth(String::new())
        );
        assert!(matches!(
            vim.execute_ex_line("restart", &mut register),
            Action::Restart { .. }
        ));
        for name in ["wviminfo", "rviminfo"] {
            assert!(matches!(
                vim.execute_ex_line(name, &mut register),
                Action::VimInfo { .. }
            ));
        }
    }

    /// Replacement offsets must stay on the active option even after a quoted title.
    #[test]
    fn diagnose_completion_handles_titles_and_used_options() {
        let vim = Vim::new(Document::new("demo"));
        let register = Register::default();
        for (head, prefix, expected) in [
            ("diagnose q", "q", "quickfix"),
            ("diagnose l", "l", "location"),
            ("diagnose quickfix open=f", "open=f", "open=false"),
            (
                "diagnose location title='Rust 错误' severity=e",
                "severity=e",
                "severity=error",
            ),
        ] {
            assert_eq!(
                vim.command_candidates(head, &register),
                Some((head.len() - prefix.len(), vec![expected.into()]))
            );
        }
        let head = "diagnose quickfix title='Rust 错误' open=false ";
        let (offset, candidates) = vim.command_candidates(head, &register).unwrap();
        assert_eq!(offset, head.len());
        assert_eq!(
            candidates,
            [
                "severity=error",
                "severity=warning",
                "severity=info",
                "severity=hint"
            ]
        );
        assert!(
            vim.command_candidates("diagnose quickfix title='Rust ", &register)
                .is_none()
        );
    }
}
