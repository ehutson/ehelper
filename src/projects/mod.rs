//! Projects: a folder on disk with its files, notes and saved calculations.

mod files;
mod notes;
mod store;
pub mod ui;

pub use store::{Calculation, Draft, Project, Store, StoreError};
