use super::lodes_wac_tiger_row::LodesWacTigerRow;
use bamcensus_core::model::identifier::HasGeoidString;
use geozero::ToWkt;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct LodesTigerOutputRow {
    geoid: String,
    lodes_field: String,
    lodes_value: serde_json::Value,
    geometry: String,
}

impl TryFrom<LodesWacTigerRow> for LodesTigerOutputRow {
    type Error = geozero::error::GeozeroError;

    fn try_from(row: LodesWacTigerRow) -> Result<Self, Self::Error> {
        let geoid = row.geoid.geoid_string();
        let lodes_field = row.value.segment.to_string();
        let lodes_value = serde_json::json![row.value.value];
        let geometry = row.geometry.to_wkt()?;
        Ok(Self {
            geoid,
            lodes_field,
            lodes_value,
            geometry,
        })
    }
}
