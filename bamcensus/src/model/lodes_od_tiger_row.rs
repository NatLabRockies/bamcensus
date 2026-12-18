use bamcensus_core::model::identifier::{Geoid, HasGeoidString};
use bamcensus_lehd::model::OdValue;
use bamcensus_tiger::model::TigerAttributes;
use geo::Geometry;
use geozero::ToWkt;
use serde::{Deserialize, Serialize};
use std::fmt::Display;

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct LodesOdTigerRow {
    pub origin: Geoid,
    pub destination: Geoid,
    pub value: OdValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_geometry: Option<Geometry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_geometry: Option<Geometry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_tiger_attributes: Option<TigerAttributes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_tiger_attributes: Option<TigerAttributes>,
}

impl LodesOdTigerRow {
    pub fn new(origin: Geoid, destination: Geoid, value: OdValue) -> Self {
        Self {
            origin,
            destination,
            value,
            origin_geometry: None,
            destination_geometry: None,
            origin_tiger_attributes: None,
            destination_tiger_attributes: None,
        }
    }

    pub fn with_origin_geometry(mut self, geometry: Option<Geometry>) -> Self {
        self.origin_geometry = geometry;
        self
    }

    pub fn with_destination_geometry(mut self, geometry: Option<Geometry>) -> Self {
        self.destination_geometry = geometry;
        self
    }

    pub fn with_origin_tiger_attributes(mut self, attrs: Option<TigerAttributes>) -> Self {
        self.origin_tiger_attributes = attrs;
        self
    }

    pub fn with_destination_tiger_attributes(mut self, attrs: Option<TigerAttributes>) -> Self {
        self.destination_tiger_attributes = attrs;
        self
    }
}

impl Display for LodesOdTigerRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let orig_wkt = match &self.origin_geometry {
            Some(g) => g.to_wkt().map_err(|_| std::fmt::Error)?,
            None => String::from("none"),
        };
        let dest_wkt = match &self.destination_geometry {
            Some(g) => g.to_wkt().map_err(|_| std::fmt::Error)?,
            None => String::from("none"),
        };
        write!(
            f,
            "{} -> {} - {} - origin:{} - destination:{}",
            self.origin.geoid_string(),
            self.destination.geoid_string(),
            self.value,
            orig_wkt,
            dest_wkt
        )
    }
}
