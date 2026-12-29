use super::acs_tiger_row::AcsTigerRow;
use bamcensus_core::model::identifier::HasGeoIdentifierString;
use geozero::ToWkt;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct AcsTigerOutputRow {
    geoid: String,
    acs_field: String,
    acs_value: serde_json::Value,
    geometry: String,
}

impl TryFrom<AcsTigerRow> for AcsTigerOutputRow {
    type Error = geozero::error::GeozeroError;

    fn try_from(row: AcsTigerRow) -> Result<Self, Self::Error> {
        let geoid = row.geoid.geo_identifier_string();
        let acs_field = row.acs_value.name.clone();
        let acs_value = row.acs_value.value.clone();
        let geometry = row.geometry.to_wkt()?;
        Ok(Self {
            geoid,
            acs_field,
            acs_value,
            geometry,
        })
    }
}
