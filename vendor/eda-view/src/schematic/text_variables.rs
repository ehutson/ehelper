//! `${NAME}` in texts.

use std::collections::HashMap;

pub type Variables = HashMap<String, String>;

/// Replaces known variables. Like KiCad, leaves unknown ones as they are.
pub fn expand(text: &str, variables: &Variables) -> String {
    // A value may use other variables, but must not loop.
    let mut text = text.to_owned();
    for _ in 0..4 {
        let next = expand_once(&text, variables);
        if next == text {
            break;
        }
        text = next;
    }
    text
}

fn expand_once(text: &str, variables: &Variables) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        let (name, end) = (&rest[start + 2..start + length], start + length + 1);
        out.push_str(&rest[..start]);
        match variables.get(name) {
            Some(value) => out.push_str(value),
            None => out.push_str(&rest[start..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_known_names_and_survives_loops() {
        let variables = Variables::from([
            ("VALUE".into(), "4k7".into()),
            ("LOOP".into(), "x${LOOP}".into()),
        ]);
        assert_eq!(expand("R ${VALUE} ${NOPE}", &variables), "R 4k7 ${NOPE}");
        assert_eq!(expand("open ${VALUE", &variables), "open ${VALUE");
        assert!(expand("${LOOP}", &variables).len() < 20);
    }
}
