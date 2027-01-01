//! Taking the mistakes out of a file, so that each costs no more than its own line.

use std::collections::HashSet;

use toml::de::{DeTable, Error};

use super::line_at;

/// More than anyone would mend one by one, as for a file that is no TOML at all.
const MOST_MISTAKES: usize = 100;

/// A file without the lines that no TOML has.
pub struct Mended {
    /// What is left, with every line at the number it had.
    pub text: String,
    /// What was wrong, by the number of its line.
    pub problems: Vec<(usize, String)>,
}

/// Takes what cannot be read out of `text`.
// The parser goes on after some mistakes by itself, but gives up on the whole file, or takes the next lines for a part of the wrong one, after others.
pub fn mend(text: &str) -> Mended {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let mut problems = Vec::new();
    // Headers reported already, which stay for what is under them.
    let mut kept = HashSet::new();
    while let Some((noticed, problem)) = first_mistake(&lines.concat(), &kept) {
        // Something left open is noticed only further down, so the line to blame is the one that all before it can do without.
        let index = (0..noticed)
            .rev()
            .find(|&before| first_mistake(&lines[..before].concat(), &kept).is_none())
            .unwrap_or(0);
        let number = index + 1;
        if problems.len() == MOST_MISTAKES {
            lines.truncate(index);
            problems.push((number, format!("{problem}, and nothing after it is read")));
            break;
        }
        if !is_header(&lines[index]) {
            blank(&mut lines[index]);
            problems.push((number, problem));
        } else if let Some(header) = readable_header(&lines[index]) {
            blank(&mut lines[index]);
            lines[index].insert_str(0, &header);
            kept.insert(number);
            problems.push((number, problem));
        } else {
            // Without its header it would go to the table above.
            let under = lines_before_header(&lines[index + 1..]);
            lines[index..=index + under].iter_mut().for_each(blank);
            problems.push((
                number,
                format!("{problem}, so what is under it is left out"),
            ));
        }
    }
    Mended {
        text: lines.concat(),
        problems,
    }
}

/// The number of the line where the parser first stumbles, but for the lines in `kept`, and what it says of it.
fn first_mistake(text: &str, kept: &HashSet<usize>) -> Option<(usize, String)> {
    let (_, mut errors) = DeTable::parse_recoverable(text);
    let start = |error: &Error| error.span().unwrap_or_default().start;
    // The parser tells of what is wrong with a value only after all else.
    errors.sort_by_key(start);
    errors.iter().find_map(|error| {
        let line = line_at(text, start(error));
        (!kept.contains(&line)).then(|| (line, error.message().to_owned()))
    })
}

/// How many of `lines` come before the first header.
fn lines_before_header(lines: &[String]) -> usize {
    let mut count = 0;
    while let Some(line) = lines.get(count)
        && !is_header(line)
    {
        count += entry_length(&lines[count..]);
    }
    count
}

/// What a value that may take several lines starts and ends with.
const BRACKETS: [(&str, &str); 4] = [("\"\"\"", "\"\"\""), ("'''", "'''"), ("[", "]"), ("{", "}")];

/// How many of `lines` the entry that starts on the first one takes, which is that one alone if it cannot be read.
// Not up to where the parser takes an entry with a mistake to end, as a value left open would take the tables after it along.
fn entry_length(lines: &[String]) -> usize {
    // The parser is asked only where a value may end, as asking it after every line takes seconds for a few hundred of them.
    let may_end = |line: &str| {
        BRACKETS
            .iter()
            .any(|(start, end)| lines[0].contains(start) && line.contains(end))
    };
    (1..=lines.len())
        // A bracket may stand in a text or a comment, so an entry that can be read by itself ends whatever it holds.
        .filter(|&length| length == 1 || may_end(&lines[length - 1]))
        .find(|&length| first_mistake(&lines[..length].concat(), &HashSet::new()).is_none())
        .unwrap_or(1)
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// The header `line` was meant to be, if that can be told.
fn readable_header(line: &str) -> Option<String> {
    let name = line.trim().split([']', '#']).next()?;
    let header = format!("{}]", name.trim_end());
    first_mistake(&header, &HashSet::new())
        .is_none()
        .then_some(header)
}

fn blank(line: &mut String) {
    let end = line.ends_with('\n');
    line.clear();
    if end {
        line.push('\n');
    }
}
