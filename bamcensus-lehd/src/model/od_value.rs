use super::OdJobSegment;
use serde::{Deserialize, Serialize};
use std::fmt::Display;

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
pub struct OdValue {
    pub segment: OdJobSegment,
    pub value: f64,
}

impl OdValue {
    pub fn new(segment: OdJobSegment, value: f64) -> OdValue {
        OdValue { segment, value }
    }
}

impl Display for OdValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}) = {}",
            self.segment,
            self.segment.description(),
            self.value,
        )
    }
}
