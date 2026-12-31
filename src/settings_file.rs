//! omotty's own settings file, `omotty/config.toml` in the XDG configuration directory.
//!
//! Everything in it is optional.
//! A key in it is added to those omotty has from the start or takes the place of one, and `unbind` gives one back.
//! The keys of the strip come before all others, so one that it has, such as Alt with H, J, K or L, does something else elsewhere only once `[keys.strip]` gives it back.
//!
//! ```toml
//! home = "https://example.com/"
//!
//! # "side-by-side" or "stacked", one below the other.
//! # Without it the columns are stacked in a window that is clearly taller than wide.
//! columns = "stacked"
//!
//! # How many seconds a closed column can be brought back.
//! # A closed terminal goes on unseen for as long, and with 0 it ends at once.
//! bring-back-within = 60
//!
//! # What the text of a page's field is edited in, as a command for the shell.
//! # Without it that is what VISUAL or EDITOR name, or else vim.
//! editor = "nvim"
//!
//! # Without these the window looks as the felis config says.
//! [window]
//! opacity = 0.9
//! blur = true
//!
//! [keys.strip]
//! "alt+left" = "focus-left"
//! "alt+b" = "unbind"
//! "ctrl+shift+up" = "font-larger"
//!
//! [keys.terminal]
//! "cmd+shift+c" = "copy-mode"
//!
//! # The keys of a page and of copy mode are named by the text they type, unless a modifier is held with them.
//! [keys.page]
//! "ge" = "bottom"
//! "ctrl+d" = "half-page-down"
//!
//! [keys.copy-mode]
//! "y" = "unbind"
//! "yy" = "copy"
//! "ctrl+j" = "half-screen-down"
//! ```

use std::collections::HashSet;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;

use omotty_core::domain::action_name::NamedAction as _;
use omotty_core::domain::settings::{Columns, KeyPlace, Keys, Settings, UNBIND};
use omotty_core::port::pages::Url;
use toml::de::{DeTable, DeValue};

use crate::look::WindowSettings;
use crate::xdg;

const FILE_NAME: &str = "config.toml";

/// What the settings file comes to.
#[derive(Debug, Default)]
pub struct Loaded {
    /// The settings, with omotty's own choice for whatever the file leaves out or gets wrong.
    pub settings: Settings,
    /// The command the user edits text with, where the file names one.
    pub editor: Option<String>,
    /// What the file says of the window's looks.
    pub window: WindowSettings,
    /// What the file gets wrong, for the user to read.
    pub problems: Vec<String>,
}

/// Reads the settings file, which need not exist.
pub fn load() -> Loaded {
    let directory = xdg::base(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::home_dir(),
        ".config",
    );
    directory.map_or_else(Loaded::default, |directory| {
        read(&directory.join("omotty").join(FILE_NAME))
    })
}

fn read(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(err) if err.kind() == ErrorKind::NotFound => Loaded::default(),
        Err(err) => Loaded {
            problems: vec![format!("{}: {err}", path.display())],
            ..Loaded::default()
        },
    }
}

/// Reads every entry of `text` that can be read, whatever is wrong with the others.
fn parse(text: &str) -> Loaded {
    // Recovering rather than giving up on the first error, so that one slip does not take every other setting away.
    let (document, errors) = DeTable::parse_recoverable(text);
    let mut reader = Reader::new(text);
    for error in &errors {
        let line = reader.line(error.span().unwrap_or_default());
        reader.broken.insert(line);
        reader.report(line, error.message().to_owned());
    }
    let mut loaded = Loaded::default();
    reader.document(document.get_ref(), &mut loaded);
    loaded.problems = reader.problems();
    loaded
}

/// Turns the entries of the file into settings, noting what is wrong with them.
struct Reader<'a> {
    text: &'a str,
    /// The lines with a syntax error, whose entries hold what the parser made up to go on.
    broken: HashSet<usize>,
    found: Vec<(usize, String)>,
}

/// One entry of a table in the file.
struct Entry<'a> {
    line: usize,
    key: &'a str,
    value: &'a DeValue<'a>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            broken: HashSet::new(),
            found: Vec::new(),
        }
    }

    /// The line `span` starts on, counted from 1.
    fn line(&self, span: Range<usize>) -> usize {
        let before = self.text.bytes().take(span.start);
        before.filter(|&byte| byte == b'\n').count() + 1
    }

    fn report(&mut self, line: usize, problem: String) {
        self.found.push((line, problem));
    }

    /// The entries of `table` but for the values on a line with a syntax error.
    fn entries<'t>(&self, table: &'t DeTable<'t>) -> Vec<Entry<'t>> {
        table
            .iter()
            .map(|(key, value)| Entry {
                line: self.line(key.span()),
                key: key.get_ref(),
                value: value.get_ref(),
            })
            // A table begins on such a line without ending there, and its own entries are asked for one by one.
            .filter(|entry| entry.value.is_table() || !self.broken.contains(&entry.line))
            .collect()
    }

    fn document(&mut self, document: &DeTable<'_>, loaded: &mut Loaded) {
        for entry in self.entries(document) {
            match entry.key {
                "home" => self.home(&entry, &mut loaded.settings),
                "columns" => self.columns(&entry, &mut loaded.settings),
                "editor" => loaded.editor = self.editor(&entry),
                "bring-back-within" => self.bring_back_within(&entry, &mut loaded.settings),
                "keys" => {
                    if let Some(places) = self.table(&entry) {
                        self.keys(places, &mut loaded.settings.keys);
                    }
                }
                "window" => {
                    if let Some(window) = self.table(&entry) {
                        self.window(window, &mut loaded.window);
                    }
                }
                _ => self.unknown(&entry, ""),
            }
        }
    }

    fn window(&mut self, table: &DeTable<'_>, window: &mut WindowSettings) {
        for entry in self.entries(table) {
            match entry.key {
                "opacity" => {
                    window.opacity = number(entry.value).filter(|n| (0.0..=1.0).contains(n));
                    if window.opacity.is_none() {
                        self.report(
                            entry.line,
                            "window.opacity is not a number from 0 to 1".to_owned(),
                        );
                    }
                }
                "blur" => {
                    window.blur = entry.value.as_bool();
                    if window.blur.is_none() {
                        self.report(entry.line, "window.blur is not true or false".to_owned());
                    }
                }
                _ => self.unknown(&entry, "window."),
            }
        }
    }

    fn keys(&mut self, places: &DeTable<'_>, keys: &mut Keys) {
        let mut elsewhere = Vec::new();
        for entry in self.entries(places) {
            let place = match entry.key {
                "strip" => KeyPlace::Strip,
                "terminal" => KeyPlace::Terminal,
                "page" => KeyPlace::Page,
                "copy-mode" => KeyPlace::CopyMode,
                _ => {
                    self.unknown(&entry, "keys.");
                    continue;
                }
            };
            let Some(bindings) = self.table(&entry) else {
                continue;
            };
            for binding in self.entries(bindings) {
                let Some(action) = binding.value.as_str() else {
                    self.report(
                        binding.line,
                        format!("\"{}\" needs the name of an action", binding.key),
                    );
                    continue;
                };
                match keys.set(place, binding.key, action) {
                    Err(bad) => self.report(binding.line, format!("\"{}\": {bad}", binding.key)),
                    Ok(()) if place != KeyPlace::Strip && action != UNBIND => {
                        elsewhere.push((binding.line, binding.key));
                    }
                    Ok(()) => {}
                }
            }
        }
        // Only now, as the table of the strip may come after the others.
        for (line, key) in elsewhere {
            if let Some(action) = keys.taken_by_strip(key) {
                let action = action.name();
                self.report(
                    line,
                    format!(
                        "\"{key}\": the strip has this key first, for \"{action}\", unless [keys.strip] gives it back with \"{UNBIND}\""
                    ),
                );
            }
        }
    }

    /// The table `entry` holds, or `None` once it is reported to hold something else.
    fn table<'t>(&mut self, entry: &Entry<'t>) -> Option<&'t DeTable<'t>> {
        let table = entry.value.as_table();
        if table.is_none() {
            self.report(entry.line, format!("{} is not a table", entry.key));
        }
        table
    }

    /// Reports that no setting has the key of `entry`, found in the table that `prefix` leads to.
    fn unknown(&mut self, entry: &Entry<'_>, prefix: &str) {
        let key = entry.key;
        self.report(entry.line, format!("there is no setting \"{prefix}{key}\""));
    }

    fn home(&mut self, entry: &Entry<'_>, settings: &mut Settings) {
        match entry.value.as_str().map(Url::parse) {
            Some(Ok(home)) => settings.home = home,
            _ => self.report(
                entry.line,
                "home is not an address such as \"https://example.com/\"".to_owned(),
            ),
        }
    }

    fn columns(&mut self, entry: &Entry<'_>, settings: &mut Settings) {
        match entry.value.as_str() {
            Some("side-by-side") => settings.columns = Columns::SideBySide,
            Some("stacked") => settings.columns = Columns::Stacked,
            _ => self.report(
                entry.line,
                "columns is not \"side-by-side\" or \"stacked\"".to_owned(),
            ),
        }
    }

    fn editor(&mut self, entry: &Entry<'_>) -> Option<String> {
        let command = entry.value.as_str().filter(|text| !text.trim().is_empty());
        if command.is_none() {
            self.report(
                entry.line,
                "editor is not a command such as \"nvim\"".to_owned(),
            );
        }
        command.map(str::to_owned)
    }

    fn bring_back_within(&mut self, entry: &Entry<'_>, settings: &mut Settings) {
        // No more than a `u32` holds, as that many seconds from now is a time every clock can tell.
        let seconds = entry
            .value
            .as_integer()
            .and_then(|integer| u32::from_str_radix(integer.as_str(), integer.radix()).ok());
        match seconds {
            Some(seconds) => settings.bring_back_within = Duration::from_secs(seconds.into()),
            None => self.report(
                entry.line,
                "bring-back-within is not a whole number of seconds".to_owned(),
            ),
        }
    }

    /// Everything reported, from the top of the file to the bottom.
    fn problems(mut self) -> Vec<String> {
        self.found.sort_by_key(|&(line, _)| line);
        self.found
            .into_iter()
            .map(|(line, problem)| format!("{FILE_NAME} line {line}: {problem}"))
            .collect()
    }
}

/// The number `value` is, written with a fraction or without.
fn number(value: &DeValue<'_>) -> Option<f32> {
    match value {
        DeValue::Float(float) => float.as_str().parse().ok(),
        DeValue::Integer(integer) => integer.as_str().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_leaves_every_setting_as_it_is() {
        let loaded = parse("");
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.problems, Vec::<String>::new());
    }

    #[test]
    fn a_missing_file_is_no_problem() {
        let loaded = read(Path::new("/nowhere/omotty/config.toml"));
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.problems, Vec::<String>::new());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_a_problem() {
        let loaded = read(&std::env::temp_dir());
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.problems.len(), 1);
    }

    #[test]
    fn the_home_page_is_the_one_in_the_file() {
        let loaded = parse("home = \"https://example.test/\"");
        assert_eq!(loaded.settings.home.as_str(), "https://example.test/");
        assert_eq!(loaded.problems, Vec::<String>::new());
    }

    #[test]
    fn a_home_that_is_no_address_is_a_problem_and_changes_nothing() {
        for home in ["\"example.test\"", "3"] {
            let loaded = parse(&format!("home = {home}"));
            assert_eq!(loaded.settings, Settings::default());
            assert_eq!(
                loaded.problems,
                vec!["config.toml line 1: home is not an address such as \"https://example.com/\""]
            );
        }
    }

    #[test]
    fn a_closed_column_can_be_brought_back_for_as_long_as_the_file_says() {
        for (written, seconds) in [("0", 0), ("300", 300), ("0x10", 16)] {
            let loaded = parse(&format!("bring-back-within = {written}"));
            let within = loaded.settings.bring_back_within;
            assert_eq!(within, Duration::from_secs(seconds));
            assert_eq!(loaded.problems, Vec::<String>::new());
        }
        for written in ["-1", "0.5", "\"60\"", "99999999999"] {
            let loaded = parse(&format!("bring-back-within = {written}"));
            assert_eq!(loaded.settings, Settings::default(), "{written}");
            assert_eq!(
                loaded.problems,
                vec!["config.toml line 1: bring-back-within is not a whole number of seconds"]
            );
        }
    }

    #[test]
    fn the_columns_are_placed_as_the_file_says() {
        for (written, columns) in [
            ("side-by-side", Columns::SideBySide),
            ("stacked", Columns::Stacked),
        ] {
            let loaded = parse(&format!("columns = \"{written}\""));
            assert_eq!(loaded.settings.columns, columns);
            assert_eq!(loaded.problems, Vec::<String>::new());
        }
    }

    #[test]
    fn columns_placed_in_no_known_way_are_a_problem_and_follow_the_window() {
        for written in ["\"diagonal\"", "2"] {
            let loaded = parse(&format!("columns = {written}"));
            assert_eq!(loaded.settings.columns, Columns::FollowWindow);
            assert_eq!(
                loaded.problems,
                vec!["config.toml line 1: columns is not \"side-by-side\" or \"stacked\""]
            );
        }
    }

    #[test]
    fn an_unknown_setting_is_a_problem_and_the_rest_applies() {
        let loaded = parse("colour = \"red\"\nhome = \"https://example.test/\"");
        assert_eq!(loaded.settings.home.as_str(), "https://example.test/");
        assert_eq!(
            loaded.problems,
            vec!["config.toml line 1: there is no setting \"colour\""]
        );
    }

    #[test]
    fn the_editor_is_the_command_the_file_names() {
        let loaded = parse("editor = \"nvim -u NONE\"");
        assert_eq!(loaded.editor.as_deref(), Some("nvim -u NONE"));
        for text in ["editor = \" \"", "editor = 1"] {
            let loaded = parse(text);
            assert_eq!(loaded.editor, None);
            assert_eq!(
                loaded.problems,
                vec!["config.toml line 1: editor is not a command such as \"nvim\""]
            );
        }
    }

    #[test]
    fn keys_are_set_where_their_table_says() {
        let loaded = parse(
            r#"
[keys.strip]
"alt+b" = "unbind"
"alt+left" = "focus-left"

[keys.terminal]
"alt+v" = "copy-mode"

[keys.page]
"ge" = "bottom"

[keys.copy-mode]
"Y" = "copy"
"#,
        );
        let mut keys = Keys::default();
        for (place, written, action) in [
            (KeyPlace::Strip, "alt+b", "unbind"),
            (KeyPlace::Strip, "alt+left", "focus-left"),
            (KeyPlace::Terminal, "alt+v", "copy-mode"),
            (KeyPlace::Page, "ge", "bottom"),
            (KeyPlace::CopyMode, "Y", "copy"),
        ] {
            keys.set(place, written, action).unwrap();
        }
        assert_eq!(loaded.settings.keys, keys);
        assert_eq!(loaded.problems, Vec::<String>::new());
    }

    #[test]
    fn a_key_that_cannot_be_bound_is_a_problem_and_the_others_apply() {
        let loaded = parse(
            r#"
[keys.strip]
"alt+x" = "explode"
"hyper+x" = "close"
"alt+y" = 3
"alt+z" = "close"

[keys.menu]
"#,
        );
        let mut keys = Keys::default();
        keys.set(KeyPlace::Strip, "alt+z", "close").unwrap();
        assert_eq!(loaded.settings.keys, keys);
        assert_eq!(
            loaded.problems,
            vec![
                "config.toml line 3: \"alt+x\": there is no action \"explode\"",
                "config.toml line 4: \"hyper+x\": there is no modifier \"hyper\", only ctrl, alt, shift and cmd",
                "config.toml line 5: \"alt+y\" needs the name of an action",
                "config.toml line 8: there is no setting \"keys.menu\"",
            ]
        );
    }

    #[test]
    fn a_key_the_strip_has_first_is_a_problem_wherever_else_it_is_bound() {
        let loaded = parse(
            r#"
[keys.copy-mode]
"alt+J" = "down"

[keys.page]
"alt+k" = "top"

[keys.terminal]
"alt+j" = "copy-mode"
"alt+v" = "copy-mode"
"alt+h" = "unbind"
"#,
        );
        assert_eq!(
            loaded.problems,
            vec![
                "config.toml line 3: \"alt+J\": the strip has this key first, for \"move-down\", unless [keys.strip] gives it back with \"unbind\"",
                "config.toml line 6: \"alt+k\": the strip has this key first, for \"focus-up\", unless [keys.strip] gives it back with \"unbind\"",
                "config.toml line 9: \"alt+j\": the strip has this key first, for \"focus-down\", unless [keys.strip] gives it back with \"unbind\"",
            ]
        );
    }

    #[test]
    fn a_key_taken_from_the_strip_can_be_bound_elsewhere_before_or_after() {
        let strip = "[keys.strip]\n\"alt+j\" = \"unbind\"\n";
        let terminal = "[keys.terminal]\n\"alt+j\" = \"scroll-down\"\n";
        for text in [format!("{strip}{terminal}"), format!("{terminal}{strip}")] {
            let mut keys = Keys::default();
            keys.set(KeyPlace::Strip, "alt+j", "unbind").unwrap();
            keys.set(KeyPlace::Terminal, "alt+j", "scroll-down")
                .unwrap();
            let loaded = parse(&text);
            assert_eq!(loaded.settings.keys, keys);
            assert_eq!(loaded.problems, Vec::<String>::new());
        }
    }

    #[test]
    fn the_window_looks_as_the_file_says_where_it_says_anything() {
        let loaded = parse("[window]\nopacity = 0.8");
        assert_eq!(
            loaded.window,
            WindowSettings {
                opacity: Some(0.8),
                blur: None
            }
        );
        let loaded = parse("[window]\nopacity = 1\nblur = true");
        assert_eq!(
            loaded.window,
            WindowSettings {
                opacity: Some(1.0),
                blur: Some(true)
            }
        );
        assert_eq!(loaded.problems, Vec::<String>::new());
    }

    #[test]
    fn looks_a_window_cannot_have_are_problems_and_change_nothing() {
        for opacity in ["1.5", "-0.1", "nan", "\"half\""] {
            let loaded = parse(&format!(
                "[window]\nopacity = {opacity}\nblur = 1\nshade = 1"
            ));
            assert_eq!(loaded.window, WindowSettings::default(), "{opacity}");
            assert_eq!(
                loaded.problems,
                vec![
                    "config.toml line 2: window.opacity is not a number from 0 to 1",
                    "config.toml line 3: window.blur is not true or false",
                    "config.toml line 4: there is no setting \"window.shade\"",
                ]
            );
        }
    }

    #[test]
    fn a_value_where_a_table_belongs_is_a_problem() {
        let loaded = parse("keys = 1");
        assert_eq!(
            loaded.problems,
            vec!["config.toml line 1: keys is not a table"]
        );
    }

    #[test]
    fn a_syntax_error_costs_its_own_line_alone() {
        let loaded = parse("colour = red\nhome = \"https://example.test/\"");
        assert_eq!(loaded.settings.home.as_str(), "https://example.test/");
        assert_eq!(
            loaded.problems,
            vec!["config.toml line 1: string values must be quoted, expected literal string"]
        );
        for slip in [
            "window.blur = yes\nwindow.opacity = 0.5",
            "[window] blur\nopacity = 0.5",
        ] {
            let loaded = parse(slip);
            assert_eq!(loaded.window.opacity, Some(0.5), "{slip}");
            assert_eq!(loaded.problems.len(), 1, "{slip}: {:?}", loaded.problems);
        }
        let loaded = parse("home = \"https://example.test/");
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.problems.len(), 1);
    }
}
