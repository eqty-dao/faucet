use std::ffi::OsString;

// Match the letsrunit cucumber runner; desktop Codex also exposes its thread ID.
const AGENT_VARIABLES: &[&str] = &[
    "CODEX_CI",
    "CODEX_THREAD_ID",
    "CLAUDECODE",
    "GEMINI_CLI",
    "CURSOR_AGENT",
];

pub fn use_json(
    json: bool,
    human: bool,
    terminal: bool,
    environment: impl Fn(&str) -> Option<OsString>,
) -> bool {
    if json || human {
        return json;
    }
    !terminal
        || AGENT_VARIABLES.iter().any(|key| {
            environment(key).is_some_and(|value| {
                let value = value.to_string_lossy();
                let value = value.trim();
                !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
            })
        })
}

pub fn ansi_supported(windows: bool, environment: impl Fn(&str) -> Option<OsString>) -> bool {
    if !windows {
        return true;
    }
    // Unknown legacy Windows consoles get readable plain text rather than raw escape codes.
    ["WT_SESSION", "ANSICON", "TERM"]
        .iter()
        .any(|key| environment(key).is_some_and(|value| !value.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_people_and_pipes_get_appropriate_defaults() {
        assert!(!use_json(false, false, true, |_| None));
        assert!(use_json(false, false, false, |_| None));
    }

    #[test]
    fn agent_signals_work_even_in_a_terminal() {
        for key in AGENT_VARIABLES {
            assert!(use_json(false, false, true, |name| {
                (name == *key).then(|| "1".into())
            }));
            for disabled in ["", " ", "0", "false", " FALSE "] {
                assert!(!use_json(false, false, true, |name| {
                    (name == *key).then(|| disabled.into())
                }));
            }
        }
    }

    #[test]
    fn explicit_flags_override_environment_and_redirection() {
        assert!(!use_json(false, true, false, |_| Some("1".into())));
        assert!(use_json(true, false, true, |_| None));
    }

    #[test]
    fn legacy_windows_consoles_use_plain_text() {
        assert!(ansi_supported(false, |_| None));
        assert!(!ansi_supported(true, |_| None));
        for key in ["WT_SESSION", "ANSICON", "TERM"] {
            assert!(ansi_supported(true, |name| (name == key).then(|| "enabled".into())));
        }
    }
}
