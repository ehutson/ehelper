//! Short messages from any feature, shown at the bottom of the window.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Done(String),
    Problem(String),
}

impl Notice {
    pub fn problem(error: impl std::fmt::Display) -> Self {
        Self::Problem(error.to_string())
    }
}
