//! Showing Markdown the way GitHub does.
//!
//! The sizes, spacing and colors come from GitHub's own style sheet, which
//! <https://github.com/sindresorhus/github-markdown-css> publishes. One CSS pixel is one point.

mod code;
mod document;
mod icons;
mod parse;
mod table;
mod text;
pub mod theme;
mod view;

pub use view::{Content, MarkdownView};
