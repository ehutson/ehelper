//! Keeps the results of a few related simulations up to date while settings change.

use std::collections::BTreeMap;

use super::models::Spread;
use super::netlist::Netlist;
use super::ngspice::Error;
use super::results::{Answer, Bias, Simulation, Waves};

/// Seconds that a simulation may take before a newer one replaces it.
const PATIENCE: f64 = 0.7;

/// One circuit to simulate.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Tells the results apart.
    pub key: u8,
    pub netlist: Netlist,
    pub spread: Spread,
}

#[derive(Default)]
pub struct Runner {
    /// What runs, or ran last.
    started: Vec<Run>,
    running: Option<(Simulation, f64)>,
    pub results: Results,
}

/// By the key of each run.
#[derive(Default)]
pub struct Results {
    pub bias: BTreeMap<u8, Bias>,
    pub response: BTreeMap<u8, Vec<[f64; 2]>>,
    pub waves: BTreeMap<u8, Waves>,
    pub errors: BTreeMap<u8, Error>,
}

impl Runner {
    /// Simulates `runs` unless their results are there already. Returns whether that has
    /// to wait a moment, so that a slider being dragged still gets answers.
    pub fn update(
        &mut self,
        runs: &[Run],
        now: f64,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> bool {
        self.receive();
        if runs.is_empty() {
            *self = Self::default();
        }
        if self.started == runs {
            return false;
        }
        let is_busy = |(_, start): &(Simulation, f64)| now - start < PATIENCE;
        if self.running.as_ref().is_some_and(is_busy) {
            return true;
        }
        self.running = Some((Simulation::start(runs.to_vec(), wake), now));
        self.started = runs.to_vec();
        false
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Forgets that it failed, and simulates again.
    pub fn retry(&mut self) {
        self.started.clear();
        self.results.errors.clear();
    }

    fn receive(&mut self) {
        while let Some((simulation, _)) = &self.running {
            let (answer, more) = simulation.next();
            if !more {
                self.running = None;
            }
            let Some(answer) = answer else {
                return;
            };
            let results = &mut self.results;
            match answer {
                Answer::Quick(key, Ok((bias, response))) => {
                    let is_current = |key: &u8| self.started.iter().any(|run| run.key == *key);
                    results.bias.retain(|key, _| is_current(key));
                    results.response.retain(|key, _| is_current(key));
                    results.waves.retain(|key, _| is_current(key));
                    results.errors.retain(|key, _| is_current(key));
                    results.bias.insert(key, bias);
                    results.response.insert(key, response);
                    results.errors.remove(&key);
                }
                Answer::Waves(key, Ok(waves)) => {
                    results.waves.insert(key, waves);
                }
                Answer::Quick(key, Err(error)) => {
                    results.bias.remove(&key);
                    results.response.remove(&key);
                    results.waves.remove(&key);
                    results.errors.insert(key, error);
                }
                Answer::Waves(key, Err(error)) => {
                    results.waves.remove(&key);
                    results.errors.insert(key, error);
                }
            }
        }
    }
}
