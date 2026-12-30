//! Coloring code.

use std::ops::Range;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Longer code stays in one color, because coloring it would hold up the window.
const LONGEST: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    String,
    Constant,
    Keyword,
    Function,
    Tag,
}

/// What GitHub gives a color, by the names that syntax definitions use.
const SCOPES: [(&str, Kind); 12] = [
    ("comment", Kind::Comment),
    ("string", Kind::String),
    ("constant", Kind::Constant),
    ("support", Kind::Constant),
    ("variable.language", Kind::Constant),
    ("keyword", Kind::Keyword),
    ("storage", Kind::Keyword),
    ("entity.name.function", Kind::Function),
    ("variable.function", Kind::Function),
    ("entity.name.class", Kind::Function),
    ("entity.name.tag", Kind::Tag),
    ("entity.other.attribute-name", Kind::Constant),
];

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

static KINDS: LazyLock<Vec<(Scope, Kind)>> = LazyLock::new(|| {
    let known = SCOPES.iter().map(|(name, kind)| {
        let scope = Scope::new(name).expect("the names are valid");
        (scope, *kind)
    });
    known.collect()
});

/// Splits the code into parts of one color. They cover all of it.
pub fn highlight(language: &str, code: &str) -> Vec<(Range<usize>, Kind)> {
    let plain = vec![(0..code.len(), Kind::Plain)];
    if language.is_empty() || code.len() > LONGEST {
        return plain;
    }
    let language = language.to_ascii_lowercase();
    let name = match language.as_str() {
        "arduino" | "ino" => "cpp",
        "shell" | "console" | "zsh" => "sh",
        "typescript" | "ts" | "jsx" | "tsx" => "js",
        "jsonc" | "json5" => "json",
        other => other,
    };
    let Some(syntax) = SYNTAXES.find_syntax_by_token(name) else {
        return plain;
    };

    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut parts: Vec<(Range<usize>, Kind)> = Vec::new();
    let mut add = |range: Range<usize>, kind| {
        if range.is_empty() {
            return;
        }
        match parts.last_mut() {
            Some((last, last_kind)) if *last_kind == kind => last.end = range.end,
            _ => parts.push((range, kind)),
        }
    };
    let mut line_start = 0;
    for line in LinesWithEndings::from(code) {
        let Ok(changes) = state.parse_line(line, &SYNTAXES) else {
            return plain;
        };
        let mut done = 0;
        for (at, change) in changes {
            add(line_start + done..line_start + at, kind(&stack));
            done = at;
            if stack.apply(&change).is_err() {
                return plain;
            }
        }
        add(line_start + done..line_start + line.len(), kind(&stack));
        line_start += line.len();
    }
    parts
}

fn kind(stack: &ScopeStack) -> Kind {
    let innermost_first = stack.scopes.iter().rev();
    innermost_first
        .filter_map(|scope| {
            let known = KINDS.iter().find(|(known, _)| known.is_prefix_of(*scope));
            known.map(|(_, kind)| *kind)
        })
        .next()
        .unwrap_or(Kind::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(language: &str, code: &str, part: &str) -> Kind {
        let parts = highlight(language, code);
        let at = code.find(part).unwrap();
        // The parts must cover all of the text, or the window can't lay it out.
        assert_eq!(parts[0].0.start, 0);
        assert!(parts.windows(2).all(|two| two[0].0.end == two[1].0.start));
        assert_eq!(parts.last().unwrap().0.end, code.len());
        parts
            .iter()
            .find(|(range, _)| range.contains(&at))
            .unwrap()
            .1
    }

    #[test]
    fn code_is_colored_by_what_it_means() {
        let sketch = "// Blink é\nvoid setup() {\n  return 13;\n}\n";
        for language in ["cpp", "Arduino"] {
            for (part, kind) in [
                ("Blink", Kind::Comment),
                ("void", Kind::Keyword),
                ("setup", Kind::Function),
                ("13", Kind::Constant),
                ("{", Kind::Plain),
            ] {
                assert_eq!(kind_of(language, sketch, part), kind, "{language}: {part}");
            }
        }
        assert_eq!(kind_of("python", "x = 'a'", "a'"), Kind::String);
        assert_eq!(kind_of("unknown", "return 1", "return"), Kind::Plain);
        assert_eq!(kind_of("", "return 1", "return"), Kind::Plain);
    }
}
