//! AC analysis of small passive networks, used for tone controls.

use num_complex::Complex64;
use std::f64::consts::TAU;

pub type Node = usize;
pub const GROUND: Node = 0;

/// Stands in for a pot turned fully to one end, which nodal analysis can't take as 0 Ω.
const MIN_RESISTANCE: f64 = 0.1;

#[derive(Clone, Copy)]
enum Part {
    Resistor(f64),
    Capacitor(f64),
}

/// Resistors and capacitors driven by a 1 V source with some output impedance.
pub struct Network {
    parts: Vec<(Node, Node, Part)>,
    input: Node,
    source_conductance: f64,
    nodes: usize,
}

impl Network {
    pub fn driven_at(input: Node, source_impedance: f64) -> Self {
        Self {
            parts: Vec::new(),
            input,
            source_conductance: 1.0 / source_impedance.max(MIN_RESISTANCE),
            nodes: input,
        }
    }

    pub fn resistor(mut self, a: Node, b: Node, ohms: f64) -> Self {
        self.push(a, b, Part::Resistor(ohms.max(MIN_RESISTANCE)));
        self
    }

    pub fn capacitor(mut self, a: Node, b: Node, farads: f64) -> Self {
        self.push(a, b, Part::Capacitor(farads));
        self
    }

    /// Adds a pot whose wiper is `position` (0 to 1) of the way from `bottom` to `top`.
    pub fn pot(self, top: Node, wiper: Node, bottom: Node, ohms: f64, position: f64) -> Self {
        self.resistor(top, wiper, ohms * (1.0 - position))
            .resistor(wiper, bottom, ohms * position)
    }

    fn push(&mut self, a: Node, b: Node, part: Part) {
        self.nodes = self.nodes.max(a).max(b);
        self.parts.push((a, b, part));
    }

    /// The magnitude of the voltage at `output` for 1 V in.
    ///
    /// Every node needs a path to ground through the parts.
    pub fn gain(&self, output: Node, frequency: f64) -> f64 {
        let n = self.nodes;
        // Each row holds the node's admittances, then the current driven into it.
        let mut rows = vec![vec![Complex64::ZERO; n + 1]; n];
        for &(a, b, part) in &self.parts {
            let admittance = match part {
                Part::Resistor(ohms) => Complex64::new(1.0 / ohms, 0.0),
                Part::Capacitor(farads) => Complex64::new(0.0, TAU * frequency * farads),
            };
            for (from, to) in [(a, b), (b, a)] {
                if from != GROUND {
                    rows[from - 1][from - 1] += admittance;
                    if to != GROUND {
                        rows[from - 1][to - 1] -= admittance;
                    }
                }
            }
        }
        rows[self.input - 1][self.input - 1] += self.source_conductance;
        rows[self.input - 1][n] = Complex64::new(self.source_conductance, 0.0);
        solve(rows)[output - 1].norm()
    }
}

/// Gaussian elimination with partial pivoting on rows of `[coefficients.., constant]`.
fn solve(mut rows: Vec<Vec<Complex64>>) -> Vec<Complex64> {
    let n = rows.len();
    for column in 0..n {
        let pivot = (column..n)
            .max_by(|&a, &b| rows[a][column].norm().total_cmp(&rows[b][column].norm()))
            .expect("column is within the matrix");
        rows.swap(column, pivot);
        let (done, below) = rows.split_at_mut(column + 1);
        let pivot_row = &done[column];
        for row in below {
            let factor = row[column] / pivot_row[column];
            for (cell, pivot_cell) in row.iter_mut().zip(pivot_row).skip(column) {
                *cell -= factor * pivot_cell;
            }
        }
    }
    let mut solution = vec![Complex64::ZERO; n];
    for i in (0..n).rev() {
        let known: Complex64 = (i + 1..n).map(|j| rows[i][j] * solution[j]).sum();
        solution[i] = (rows[i][n] - known) / rows[i][i];
    }
    solution
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divides_a_voltage() {
        let gain = Network::driven_at(1, 1e3)
            .resistor(1, 2, 9e3)
            .resistor(2, GROUND, 10e3)
            .gain(2, 1e3);
        assert!((gain - 0.5).abs() < 1e-12);
    }

    #[test]
    fn low_pass_is_three_db_down_at_its_corner() {
        let corner = 1.0 / (TAU * 10e3 * 10e-9);
        let gain = Network::driven_at(1, 0.1)
            .resistor(1, 2, 10e3 - 0.1)
            .capacitor(2, GROUND, 10e-9)
            .gain(2, corner);
        assert!((gain - 0.5f64.sqrt()).abs() < 1e-9);
    }
}
