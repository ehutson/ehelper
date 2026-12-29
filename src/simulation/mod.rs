//! Simulates a KiCad schematic with ngspice.
//!
//! [`circuit`] takes the parts and connections from the drawing, [`matching`] decides
//! what each part is, [`netlist`] writes that down for ngspice, and [`results`] runs it
//! in the background. [`setup`] is what the user can change.

pub mod circuit;
pub mod matching;
pub mod models;
pub mod netlist;
pub mod ngspice;
pub mod player;
pub mod recording;
pub mod recording_ui;
pub mod results;
pub mod runner;
pub mod saved;
pub mod setup;
pub mod ui;
