use bamcensus_acs::model::AcsValue;
use bamcensus_core::model::identifier::{Geoid, HasGeoidString};
use bamcensus_tiger::model::TigerAttributes;
use geo::Geometry;
use geozero::ToWkt;
use serde::{Deserialize, Serialize};
use std::fmt::Display;

#[derive(Deserialize, Serialize)]
pub struct AcsTigerRow {
    pub geoid: Geoid,
    pub acs_value: AcsValue,
    pub geometry: Geometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiger_attributes: Option<TigerAttributes>,
}

impl AcsTigerRow {
    pub fn new(geoid: Geoid, acs_value: AcsValue, geometry: Geometry) -> AcsTigerRow {
        AcsTigerRow {
            geoid,
            acs_value,
            geometry,
            tiger_attributes: None,
        }
    }

    pub fn with_tiger_attributes(mut self, tiger_attributes: Option<TigerAttributes>) -> Self {
        self.tiger_attributes = tiger_attributes;
        self
    }
}

impl Display for AcsTigerRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let wkt = self.geometry.to_wkt().map_err(|_| std::fmt::Error)?;
        write!(
            f,
            "{} - {} - {}",
            self.geoid.geoid_string(),
            self.acs_value,
            wkt
        )
    }
}
