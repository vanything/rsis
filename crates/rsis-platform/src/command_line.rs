//! Command-line conventions shared by the setup runtime and the uninstaller.
//!
//! Generated binaries take `--kebab-case` switches. For migration from NSIS
//! and Inno Setup, Windows-style `/SWITCH` arguments are accepted as aliases
//! and folded into the canonical switches before the argument parser runs.

use std::ffi::{OsStr, OsString};

const SILENT: &str = "--silent";
const PASSIVE: &str = "--passive";

/// Windows-style flag aliases: `(alias, canonical switch)`.
const FLAG_ALIASES: &[(&str, &str)] = &[
    ("/s", SILENT),
    ("/verysilent", SILENT),
    // Inno Setup: `/SILENT` keeps a visible progress window, `/VERYSILENT` shows nothing.
    ("/silent", PASSIVE),
    ("/passive", PASSIVE),
    ("/gui", "--gui"),
    ("/uninstall", "--uninstall"),
    ("/repair", "--repair"),
    ("/?", "--help"),
    ("/help", "--help"),
];

/// Windows-style value aliases: `(alias prefix, canonical prefix)`.
const VALUE_ALIASES: &[(&str, &str)] = &[
    ("/d=", "--dir="),
    ("/dir=", "--dir="),
    ("/components=", "--components="),
    ("/tasks=", "--tasks="),
    ("/profile=", "--profile="),
    ("/lang=", "--lang="),
    ("/log=", "--log="),
    ("/extract=", "--extract="),
];

/// Switches without a value; repeating one (directly or through an alias)
/// means the same as passing it once.
const BOOLEAN_SWITCHES: &[&str] = &[
    SILENT,
    PASSIVE,
    "--gui",
    "--uninstall",
    "--repair",
    "--help",
];

/// Switches whose value may follow as the next argument.
const VALUE_SWITCHES: &[&str] = &[
    "--dir",
    "--components",
    "--tasks",
    "--profile",
    "--lang",
    "--log",
    "--extract",
];

/// Names that end the path of an unquoted `/D=<path>` when they follow it as
/// their own argument.
const SWITCH_NAMES: &[&str] = &[
    "s",
    "verysilent",
    "silent",
    "suppressmsgboxes",
    "passive",
    "gui",
    "uninstall",
    "repair",
    "?",
    "help",
    "dir",
    "d",
    "components",
    "tasks",
    "profile",
    "lang",
    "log",
    "extract",
];

/// An unquoted `/D=<path>` found on the raw command line.
struct DirectorySwitch {
    /// Position of the argument that carries the first fragment of the path.
    index: usize,
    switch: OsString,
}

struct RawToken {
    start: usize,
    end: usize,
    quoted: bool,
}

enum Fold {
    Keep,
    Switch(OsString),
    Drop,
}

/// Folds Windows-style aliases into canonical switches.
///
/// `raw_command_line` is the command line before argument splitting (Windows).
/// It is only needed for the NSIS form `/D=<path>`, where the path is unquoted
/// even when it contains spaces; without it, a quoted `/D=` still works.
pub fn canonical_switches<I>(raw_command_line: Option<&str>, arguments: I) -> Vec<OsString>
where
    I: IntoIterator<Item = OsString>,
{
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let directory = raw_command_line.and_then(|raw| directory_switch(raw, &arguments));
    let suppress_as_silent = arguments
        .iter()
        .any(|argument| is_alias(argument, "/suppressmsgboxes"))
        && !arguments.iter().any(|argument| {
            is_alias(argument, "/silent") || argument.as_os_str() == OsStr::new(PASSIVE)
        });
    let mut canonical = Vec::with_capacity(arguments.len());
    let mut directory_tail = false;
    let mut expects_value = false;
    for (index, argument) in arguments.iter().enumerate() {
        if let Some(directory) = &directory
            && directory.index == index
        {
            canonical.push(directory.switch.clone());
            directory_tail = true;
            continue;
        }
        if directory_tail {
            // After an unquoted `/D=` everything belongs to the path, except
            // switches and the value that follows a switch.
            if expects_value {
                canonical.push(argument.clone());
                expects_value = false;
                continue;
            }
            let Fold::Switch(switch) = fold(argument, suppress_as_silent) else {
                continue;
            };
            expects_value = takes_separate_value(&switch);
            if !is_repeated(&switch, &canonical) {
                canonical.push(switch);
            }
            continue;
        }
        match fold(argument, suppress_as_silent) {
            Fold::Keep => canonical.push(argument.clone()),
            Fold::Switch(switch) => {
                if !is_repeated(&switch, &canonical) {
                    canonical.push(switch);
                }
            }
            Fold::Drop => {}
        }
    }
    canonical
}

fn is_repeated(switch: &OsStr, canonical: &[OsString]) -> bool {
    switch
        .to_str()
        .is_some_and(|switch| BOOLEAN_SWITCHES.contains(&switch))
        && canonical.iter().any(|known| known == switch)
}

/// Whether the switch is given as `--name value` rather than `--name=value`.
fn takes_separate_value(switch: &OsStr) -> bool {
    switch
        .to_str()
        .is_some_and(|switch| VALUE_SWITCHES.contains(&switch))
}

fn fold(argument: &OsStr, suppress_as_silent: bool) -> Fold {
    let Some(text) = argument.to_str() else {
        return Fold::Keep;
    };
    if text.starts_with("--") && is_switch(text) {
        return Fold::Switch(argument.to_os_string());
    }
    if !text.starts_with('/') {
        return Fold::Keep;
    }
    let lower = text.to_ascii_lowercase();
    // Inno Setup's `/SUPPRESSMSGBOXES` only modifies a silent install; alone it
    // asks for an unattended install, which is `--silent` here.
    if lower == "/suppressmsgboxes" {
        return if suppress_as_silent {
            Fold::Switch(OsString::from(SILENT))
        } else {
            Fold::Drop
        };
    }
    if let Some((_, canonical)) = FLAG_ALIASES.iter().find(|(alias, _)| lower == *alias) {
        return Fold::Switch(OsString::from(*canonical));
    }
    if let Some((alias, canonical)) = VALUE_ALIASES
        .iter()
        .find(|(alias, _)| lower.starts_with(alias))
    {
        return Fold::Switch(OsString::from(format!(
            "{canonical}{}",
            &text[alias.len()..]
        )));
    }
    Fold::Keep
}

fn is_alias(argument: &OsStr, prefix: &str) -> bool {
    argument
        .to_str()
        .is_some_and(|text| text.to_ascii_lowercase().starts_with(prefix))
}

fn directory_switch(raw: &str, arguments: &[OsString]) -> Option<DirectorySwitch> {
    let tokens = raw_tokens(raw);
    let start = tokens.iter().find(|token| {
        !token.quoted && starts_with_ignore_case(&raw[token.start..token.end], "/d=")
    })?;
    let path_end = tokens
        .iter()
        .filter(|token| token.start > start.start)
        .find(|token| !token.quoted && is_switch(&raw[token.start..token.end]))
        .map_or(raw.len(), |token| token.start);
    let path = unquote(raw[start.start + 3..path_end].trim_end());
    if path.is_empty() {
        return None;
    }
    let index = arguments
        .iter()
        .position(|argument| is_alias(argument, "/d="))?;
    Some(DirectorySwitch {
        index,
        switch: OsString::from(format!("--dir={path}")),
    })
}

/// Splits a raw command line into tokens, remembering where each one starts.
fn raw_tokens(raw: &str) -> Vec<RawToken> {
    let mut tokens = Vec::new();
    let mut inside_quotes = false;
    let mut start: Option<(usize, bool)> = None;
    for (index, ch) in raw.char_indices() {
        match ch {
            '"' => {
                inside_quotes = !inside_quotes;
                if start.is_none() {
                    start = Some((index, true));
                }
            }
            _ if ch.is_whitespace() && !inside_quotes => {
                if let Some((start, quoted)) = start.take() {
                    tokens.push(RawToken {
                        start,
                        end: index,
                        quoted,
                    });
                }
            }
            _ => {
                if start.is_none() {
                    start = Some((index, false));
                }
            }
        }
    }
    if let Some((start, quoted)) = start {
        tokens.push(RawToken {
            start,
            end: raw.len(),
            quoted,
        });
    }
    tokens
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn is_switch(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for prefix in ["/", "--"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let name = rest.split(['=', ' ', '\t']).next().unwrap_or("");
            if SWITCH_NAMES.contains(&name) && (prefix == "/" || name.len() > 1) {
                return true;
            }
        }
    }
    false
}

/// Removes the quotes around a whole value and one stray closing quote.
fn unquote(text: &str) -> &str {
    let text = text.strip_suffix('"').unwrap_or(text);
    if text.len() >= 2 && text.starts_with('"') {
        &text[1..]
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::canonical_switches;
    use std::ffi::OsString;

    fn fold(raw: Option<&str>, arguments: &[&str]) -> Vec<String> {
        canonical_switches(raw, arguments.iter().map(OsString::from))
            .iter()
            .map(|argument| argument.to_string_lossy().to_string())
            .collect()
    }

    #[test]
    fn canonical_switches_pass_through() {
        assert_eq!(
            fold(None, &["--silent", "--dir", "C:\\App", "--components=a,b"]),
            ["--silent", "--dir", "C:\\App", "--components=a,b"]
        );
    }

    #[test]
    fn windows_flags_fold_case_insensitively() {
        assert_eq!(fold(None, &["/S"]), ["--silent"]);
        assert_eq!(fold(None, &["/VerYSilent"]), ["--silent"]);
        assert_eq!(fold(None, &["/silent"]), ["--passive"]);
        assert_eq!(fold(None, &["/PASSIVE"]), ["--passive"]);
        assert_eq!(
            fold(None, &["/GUI", "/UNINSTALL", "/REPAIR"]),
            ["--gui", "--uninstall", "--repair"]
        );
        assert_eq!(fold(None, &["/?"]), ["--help"]);
        assert_eq!(fold(None, &["/HELP"]), ["--help"]);
    }

    #[test]
    fn suppress_msg_boxes_modifies_the_silent_mode() {
        assert_eq!(fold(None, &["/SUPPRESSMSGBOXES"]), ["--silent"]);
        assert_eq!(fold(None, &["/SILENT", "/SUPPRESSMSGBOXES"]), ["--passive"]);
        assert_eq!(
            fold(None, &["/SUPPRESSMSGBOXES", "/VERYSILENT"]),
            ["--silent"]
        );
        assert_eq!(fold(None, &["/S", "--silent", "/VERYSILENT"]), ["--silent"]);
        assert_eq!(
            fold(None, &["--passive", "/SUPPRESSMSGBOXES"]),
            ["--passive"]
        );
    }

    #[test]
    fn windows_values_keep_their_case() {
        assert_eq!(fold(None, &["/d=C:\\App"]), ["--dir=C:\\App"]);
        assert_eq!(fold(None, &["/DIR=C:\\App"]), ["--dir=C:\\App"]);
        assert_eq!(
            fold(None, &["/COMPONENTS=Core,docs"]),
            ["--components=Core,docs"]
        );
        assert_eq!(fold(None, &["/LANG=en-US"]), ["--lang=en-US"]);
        assert_eq!(
            fold(None, &["/LOG=C:\\Temp\\x.log"]),
            ["--log=C:\\Temp\\x.log"]
        );
        assert_eq!(fold(None, &["/EXTRACT=C:\\Out"]), ["--extract=C:\\Out"]);
    }

    #[test]
    fn nsis_directory_takes_the_unquoted_remainder() {
        assert_eq!(
            fold(
                Some("\"C:\\Setup.exe\" /S /D=C:\\Program Files\\App"),
                &["/S", "/D=C:\\Program", "Files\\App"]
            ),
            ["--silent", "--dir=C:\\Program Files\\App"]
        );
    }

    #[test]
    fn nsis_directory_stops_at_a_following_switch() {
        assert_eq!(
            fold(
                Some("setup.exe /D=C:\\Program Files\\App /LOG=C:\\Temp\\rsis.log"),
                &["/D=C:\\Program", "Files\\App", "/LOG=C:\\Temp\\rsis.log"]
            ),
            ["--dir=C:\\Program Files\\App", "--log=C:\\Temp\\rsis.log"]
        );
        assert_eq!(
            fold(
                Some("setup.exe /D=C:\\Apps\\Rsis /S"),
                &["/D=C:\\Apps\\Rsis", "/S"]
            ),
            ["--dir=C:\\Apps\\Rsis", "--silent"]
        );
        assert_eq!(
            fold(
                Some("setup.exe /D=C:\\Program Files\\App --passive"),
                &["/D=C:\\Program", "Files\\App", "--passive"]
            ),
            ["--dir=C:\\Program Files\\App", "--passive"]
        );
    }

    #[test]
    fn switches_after_a_directory_keep_their_values() {
        assert_eq!(
            fold(
                Some(
                    "setup.exe /S /D=C:\\Program Files\\App --profile minimal --log C:\\Temp\\rsis.log"
                ),
                &[
                    "/S",
                    "/D=C:\\Program",
                    "Files\\App",
                    "--profile",
                    "minimal",
                    "--log",
                    "C:\\Temp\\rsis.log"
                ]
            ),
            [
                "--silent",
                "--dir=C:\\Program Files\\App",
                "--profile",
                "minimal",
                "--log",
                "C:\\Temp\\rsis.log"
            ]
        );
    }

    #[test]
    fn quoted_directory_does_not_need_the_raw_command_line() {
        assert_eq!(
            fold(
                Some("setup.exe /S \"/D=C:\\Program Files\\App\""),
                &["/S", "/D=C:\\Program Files\\App"]
            ),
            ["--silent", "--dir=C:\\Program Files\\App"]
        );
        assert_eq!(
            fold(None, &["/D=C:\\Program Files\\App"]),
            ["--dir=C:\\Program Files\\App"]
        );
    }

    #[test]
    fn directory_value_may_carry_quotes() {
        assert_eq!(
            fold(
                Some("setup.exe /D=\"C:\\Program Files\\App\""),
                &["/D=C:\\Program Files\\App"]
            ),
            ["--dir=C:\\Program Files\\App"]
        );
    }

    #[test]
    fn directory_inside_a_quoted_argument_is_not_a_switch() {
        assert_eq!(
            fold(Some("setup.exe \"/x /d=inner\""), &["/x /d=inner"]),
            ["/x /d=inner"]
        );
    }

    #[test]
    fn empty_nsis_directory_falls_back_to_the_alias() {
        assert_eq!(fold(Some("setup.exe /D="), &["/D="]), ["--dir="]);
    }

    #[test]
    fn unknown_windows_style_arguments_are_left_to_the_parser() {
        assert_eq!(
            fold(None, &["/NORESTART", "/ncrc"]),
            ["/NORESTART", "/ncrc"]
        );
    }
}
