//! Showing PDFs in the app.
//!
//! Poppler draws the pages and says where the words are. It is what Ubuntu's own
//! document viewer uses too, and its programs run separately, so a damaged file
//! can't take the app down with it.

pub mod external;
mod layout;
mod loader;
mod page_text;
pub mod poppler;
mod tiles;
mod view;

use std::path::Path;

pub use view::PdfView;

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}
