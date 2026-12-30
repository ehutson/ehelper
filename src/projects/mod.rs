//! Projects: a folder on disk with its files, notes and saved calculations.

mod autosave;
mod diagram;
mod diagram_view;
mod files;
mod image_view;
mod note_editor;
mod note_images;
mod notes;
mod pdf;
mod search;
mod store;
mod table;
mod table_editor;
mod text_file;
pub mod ui;
mod zoom;

pub use store::{Calculation, Draft, Project, Store, StoreError};
