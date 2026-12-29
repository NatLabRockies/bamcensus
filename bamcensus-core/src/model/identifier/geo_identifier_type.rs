use std::fmt::Display;
use std::str::FromStr;

use super::{fips, GeoIdentifier, GeoidType};
use crate::error::GeoIdentifierError;
use clap::ValueEnum;
use itertools::Itertools;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ValueEnum, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GeoIdentifierType {
    State,
    County,
    CountySubdivision,
    Place,
    CensusTract,
    BlockGroup,
    Block,
    UrbanArea,
    Cbsa,
    Csa,
    Zcta,
}

impl Display for GeoIdentifierType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            GeoIdentifierType::State => "state",
            GeoIdentifierType::County => "county",
            GeoIdentifierType::CountySubdivision => "county_subdivision",
            GeoIdentifierType::Place => "place",
            GeoIdentifierType::CensusTract => "census_tract",
            GeoIdentifierType::BlockGroup => "block_group",
            GeoIdentifierType::Block => "block",
            GeoIdentifierType::UrbanArea => "urban_area",
            GeoIdentifierType::Cbsa => "cbsa",
            GeoIdentifierType::Csa => "csa",
            GeoIdentifierType::Zcta => "zcta",
        };
        write!(f, "{s}")
    }
}

impl FromStr for GeoIdentifierType {
    type Err = GeoIdentifierError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "state" => Ok(GeoIdentifierType::State),
            "county" => Ok(GeoIdentifierType::County),
            "county_subdivision" | "county-subdivision" => Ok(GeoIdentifierType::CountySubdivision),
            "place" => Ok(GeoIdentifierType::Place),
            "census_tract" | "census-tract" => Ok(GeoIdentifierType::CensusTract),
            "block_group" | "block-group" => Ok(GeoIdentifierType::BlockGroup),
            "block" => Ok(GeoIdentifierType::Block),
            "urban_area" | "urban-area" => Ok(GeoIdentifierType::UrbanArea),
            "cbsa" => Ok(GeoIdentifierType::Cbsa),
            "csa" => Ok(GeoIdentifierType::Csa),
            "zcta" => Ok(GeoIdentifierType::Zcta),
            other => Err(GeoIdentifierError::UnknownIdentifierType {
                value: other.to_string(),
            }),
        }
    }
}

impl From<GeoidType> for GeoIdentifierType {
    fn from(value: GeoidType) -> Self {
        match value {
            GeoidType::State => GeoIdentifierType::State,
            GeoidType::County => GeoIdentifierType::County,
            GeoidType::CountySubdivision => GeoIdentifierType::CountySubdivision,
            GeoidType::Place => GeoIdentifierType::Place,
            GeoidType::CensusTract => GeoIdentifierType::CensusTract,
            GeoidType::BlockGroup => GeoIdentifierType::BlockGroup,
            GeoidType::Block => GeoIdentifierType::Block,
        }
    }
}

impl TryFrom<GeoIdentifierType> for GeoidType {
    type Error = GeoIdentifierError;

    fn try_from(value: GeoIdentifierType) -> Result<Self, Self::Error> {
        match value {
            GeoIdentifierType::State => Ok(GeoidType::State),
            GeoIdentifierType::County => Ok(GeoidType::County),
            GeoIdentifierType::CountySubdivision => Ok(GeoidType::CountySubdivision),
            GeoIdentifierType::Place => Ok(GeoidType::Place),
            GeoIdentifierType::CensusTract => Ok(GeoidType::CensusTract),
            GeoIdentifierType::BlockGroup => Ok(GeoidType::BlockGroup),
            GeoIdentifierType::Block => Ok(GeoidType::Block),
            other @ (GeoIdentifierType::UrbanArea
            | GeoIdentifierType::Cbsa
            | GeoIdentifierType::Csa
            | GeoIdentifierType::Zcta) => Err(GeoIdentifierError::NotAGeoid {
                identifier_type: other,
            }),
        }
    }
}

impl GeoIdentifierType {
    pub fn identifier_from_str(&self, value: &str) -> Result<GeoIdentifier, GeoIdentifierError> {
        if !value.is_ascii() {
            return Err(GeoIdentifierError::NonAscii {
                value: value.to_string(),
            });
        }
        if let Ok(geoid_type) = GeoidType::try_from(*self) {
            return Ok(GeoIdentifier::Geoid(geoid_type.geoid_from_str(value)?));
        }

        let expected_len = match self {
            GeoIdentifierType::UrbanArea | GeoIdentifierType::Cbsa | GeoIdentifierType::Zcta => {
                (5, "5")
            }
            GeoIdentifierType::Csa => (3, "3"),
            _ => unreachable!("all GeoidType variants handled above"),
        };

        if value.len() != expected_len.0 {
            return Err(GeoIdentifierError::ExpectedLength {
                identifier_type: *self,
                expected: expected_len.1,
                found: value.to_string(),
            });
        }

        self.identifier_from_slice_of_strings(&[value.to_string()])
    }

    pub fn identifier_from_slice_of_strings(
        &self,
        vals: &[String],
    ) -> Result<GeoIdentifier, GeoIdentifierError> {
        if let Ok(geoid_type) = GeoidType::try_from(*self) {
            return Ok(GeoIdentifier::Geoid(
                geoid_type.geoid_from_slice_of_strings(vals)?,
            ));
        }

        let arr = as_u64s(vals)?;
        if arr.len() != 1 {
            return Err(GeoIdentifierError::ColumnCountMismatch {
                identifier_type: *self,
                expected: 1,
                found: arr.len(),
                values: arr.into_iter().join(","),
            });
        }

        match self {
            GeoIdentifierType::UrbanArea => Ok(GeoIdentifier::UrbanArea(fips::UrbanArea(arr[0]))),
            GeoIdentifierType::Cbsa => Ok(GeoIdentifier::Cbsa(fips::Cbsa(arr[0]))),
            GeoIdentifierType::Csa => Ok(GeoIdentifier::Csa(fips::Csa(arr[0]))),
            GeoIdentifierType::Zcta => {
                Ok(GeoIdentifier::Zcta(fips::ZipCodeTabulationArea(arr[0])))
            }
            _ => unreachable!("all GeoidType variants handled above"),
        }
    }
}

fn as_u64s(arr: &[String]) -> Result<Vec<u64>, GeoIdentifierError> {
    arr.iter()
        .map(|v| {
            v.parse::<u64>()
                .map_err(|source| GeoIdentifierError::InvalidNumericComponent {
                    value: v.clone(),
                    source,
                })
        })
        .collect()
}
