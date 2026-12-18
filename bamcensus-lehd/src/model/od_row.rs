use super::{OdJobSegment, OdValue};
use bamcensus_core::model::identifier::{Geoid, GeoidType};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
#[allow(non_snake_case)]
pub struct OdRow {
    pub w_geocode: String,
    pub h_geocode: String,
    pub S000: f64,
    pub SA01: f64,
    pub SA02: f64,
    pub SA03: f64,
    pub SE01: f64,
    pub SE02: f64,
    pub SE03: f64,
    pub SI01: f64,
    pub SI02: f64,
    pub SI03: f64,
    pub createdate: String,
}

impl OdRow {
    pub fn get(&self, segment: &OdJobSegment) -> f64 {
        match segment {
            OdJobSegment::S000 => self.S000,
            OdJobSegment::SA01 => self.SA01,
            OdJobSegment::SA02 => self.SA02,
            OdJobSegment::SA03 => self.SA03,
            OdJobSegment::SE01 => self.SE01,
            OdJobSegment::SE02 => self.SE02,
            OdJobSegment::SE03 => self.SE03,
            OdJobSegment::SI01 => self.SI01,
            OdJobSegment::SI02 => self.SI02,
            OdJobSegment::SI03 => self.SI03,
        }
    }

    pub fn origin_geoid(&self) -> Result<Geoid, crate::error::LehdError> {
        Ok(GeoidType::Block.geoid_from_str(&self.h_geocode)?)
    }

    pub fn destination_geoid(&self) -> Result<Geoid, crate::error::LehdError> {
        Ok(GeoidType::Block.geoid_from_str(&self.w_geocode)?)
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
pub struct OdRecord {
    pub origin: Geoid,
    pub destination: Geoid,
    pub values: Vec<OdValue>,
}

impl OdRecord {
    pub fn new(origin: Geoid, destination: Geoid, values: Vec<OdValue>) -> Self {
        Self {
            origin,
            destination,
            values,
        }
    }
}
