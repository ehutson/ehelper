//! Drawing a Mermaid diagram as an SVG picture.

use std::panic::{self, AssertUnwindSafe};
use std::time::Duration;

use merman::theme::{Appearance, Color, ThemeCompiler, ThemeSelection};
use merman::{
    MermaidEngine, OperationControl, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgRequest,
};

/// Diagrams take a few milliseconds. This keeps an odd one from freezing the window.
const TIME_LIMIT: Duration = Duration::from_secs(1);

/// Mermaid's own dark theme is hard to read, so both modes use this one. Ubuntu comes with the
/// Liberation fonts.
const THEME: &str = r#"{
    "schema_version": 2,
    "extends": "studio",
    "typography": {
        "sans": ["Liberation Sans", "Arial", "sans-serif"],
        "mono": ["Liberation Mono", "monospace"]
    }
}"#;

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

/// Returns what is wrong with the text if it can't be drawn.
pub fn draw(text: &str, dark: bool) -> Result<Drawing, String> {
    // A fault in the library must not take unsaved notes down with it.
    panic::catch_unwind(AssertUnwindSafe(|| render(text, dark)))
        .unwrap_or_else(|_| Err("the drawing library failed".to_owned()))
}

fn render(text: &str, dark: bool) -> Result<Drawing, String> {
    // The app can only show plain text inside a picture, not HTML.
    let config = SourcePresentationConfig::from_value(serde_json::json!({
        "htmlLabels": false,
        "flowchart": { "htmlLabels": false },
        "class": { "htmlLabels": false },
        "state": { "htmlLabels": false },
    }));
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let theme = ThemeCompiler::new()
        .compile_json(THEME.as_bytes(), Some(appearance))
        .map_err(|error| error.to_string())?;
    let renderer =
        Renderer::new().with_presentation_engine(MermaidEngine::new().with_site_config(config));
    let control = OperationControl::new().with_deadline(TIME_LIMIT);
    let request = SvgRequest::default()
        .with_native_theme(ThemeSelection::compiled(theme))
        .with_background(Color::TRANSPARENT);
    match renderer.render(RenderRequest::svg(text, control, request)) {
        Ok(RenderOutput::Svg(Some(output))) => {
            let svg = output.svg().to_owned();
            let (width, height) = size(&svg).ok_or("the drawing has no size")?;
            Ok(Drawing { svg, width, height })
        }
        Ok(_) => Err("the kind of diagram isn't known".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// Reads the size from the opening tag. Some kinds have no width there, but all have a view box.
fn size(svg: &str) -> Option<(f32, f32)> {
    let tag = &svg[svg.find("<svg")?..];
    let (_, view) = tag[..tag.find('>')?].split_once(" viewBox=\"")?;
    let mut numbers = view.split_once('"')?.0.split_whitespace().skip(2);
    let mut next = || {
        let value: f32 = numbers.next()?.parse().ok()?;
        (value.is_finite() && value > 0.0).then_some(value)
    };
    Some((next()?, next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [(&str, &str); 9] = [
        (
            "flowchart LR\n G([Guitar]) --> B[Buffer<br/>TL072] -->|wet| M((Mix))\n P[(9V)] -.-> B",
            "Guitar",
        ),
        (
            "flowchart TD\n subgraph power [Supply]\n  J[Jack] --> R[R1 100Ω]\n end\n R ==> Q[J201]",
            "R1 100Ω",
        ),
        (
            "sequenceDiagram\n participant E as ESP32\n E->>S: read\n loop every 60 s\n  S-->>E: data\n end",
            "every 60 s",
        ),
        (
            "stateDiagram-v2\n [*] --> Bypass\n Bypass --> Engaged: footswitch",
            "footswitch",
        ),
        (
            "gantt\n title Build\n dateFormat YYYY-MM-DD\n section Board\n Etch :2027-01-02, 2d",
            "Etch",
        ),
        ("pie title Current\n \"LED\" : 5\n \"JFET\" : 2", "LED"),
        ("mindmap\n root((Fuzz))\n  Tone", "Tone"),
        (
            "classDiagram\n Sensor <|-- BME280\n Sensor : +read()",
            "BME280",
        ),
        ("erDiagram\n BOARD ||--|{ PART : uses", "uses"),
    ];

    /// The text without tags, as each word can have its own.
    fn shown_text(svg: &str) -> String {
        let parts = svg.split('<').filter_map(|part| part.split_once('>'));
        parts.map(|(_, text)| text).collect()
    }

    #[test]
    fn draws_the_common_kinds_with_their_text() {
        for dark in [false, true] {
            for (text, label) in KINDS {
                let drawing = draw(text, dark).unwrap_or_else(|error| panic!("{text}: {error}"));
                assert!(shown_text(&drawing.svg).contains(label), "{text}");
                assert!(!drawing.svg.contains("foreignObject"), "{text}");
                assert!(drawing.width > 10.0 && drawing.height > 10.0, "{text}");
            }
        }
    }

    #[test]
    fn dark_and_light_differ() {
        let text = KINDS[0].0;
        assert_ne!(draw(text, false), draw(text, true));
    }

    #[test]
    fn follows_a_theme_chosen_in_the_note() {
        for (text, _) in KINDS {
            let themed = format!("%%{{init: {{\"theme\": \"forest\"}}}}%%\n{text}");
            assert!(draw(&themed, true).is_ok(), "{text}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        for text in ["", "nonsense", "flowchart LR\n A[Guitar --> B"] {
            let error = draw(text, false).unwrap_err();
            assert!(!error.is_empty(), "{text}");
        }
    }
}
