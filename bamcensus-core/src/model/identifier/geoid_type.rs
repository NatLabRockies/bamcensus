use std::fmt::Display;

use super::{fips, geoid::Geoid};
use crate::error::GeoidError;
use clap::ValueEnum;
use itertools::Itertools;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ValueEnum, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GeoidType {
    State,
    County,
    CountySubdivision,
    Place,
    CensusTract,
    BlockGroup,
    Block,
}

impl Display for GeoidType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            GeoidType::State => String::from("state"),
            GeoidType::County => String::from("county"),
            GeoidType::CountySubdivision => String::from("county_subdivision"),
            GeoidType::Place => String::from("place"),
            GeoidType::CensusTract => String::from("census_tract"),
            GeoidType::BlockGroup => String::from("block_group"),
            GeoidType::Block => String::from("block"),
        };
        write!(f, "{s}")
    }
}

impl GeoidType {
    pub fn geoid_from_str(&self, value: &str) -> Result<Geoid, GeoidError> {
        if !value.is_ascii() {
            return Err(GeoidError::NonAscii {
                value: value.to_string(),
            });
        }
        let value_len = value.len();
        match self {
            GeoidType::State => {
                if value_len != 2 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "2",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[value.to_string()])
                }
            }
            GeoidType::County => {
                if value_len != 5 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "5",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..5].to_string(),
                    ])
                }
            }
            GeoidType::CountySubdivision => {
                if value_len != 10 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "10",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..5].to_string(),
                        value[5..10].to_string(),
                    ])
                }
            }
            GeoidType::Place => {
                if value_len != 7 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "7",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..7].to_string(),
                    ])
                }
            }
            GeoidType::CensusTract => {
                if value_len != 11 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "11",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..5].to_string(),
                        value[5..11].to_string(),
                    ])
                }
            }
            GeoidType::BlockGroup => {
                if value_len != 12 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "12",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..5].to_string(),
                        value[5..11].to_string(),
                        value[11..12].to_string(),
                    ])
                }
            }
            GeoidType::Block => {
                if value_len != 15 && value_len != 16 {
                    Err(GeoidError::ExpectedLength {
                        geoid_type: *self,
                        expected: "15 or 16",
                        found: value.to_string(),
                    })
                } else {
                    self.geoid_from_slice_of_strings(&[
                        value[0..2].to_string(),
                        value[2..5].to_string(),
                        value[5..11].to_string(),
                        value[11..].to_string(),
                    ])
                }
            }
        }
    }
    pub fn geoid_from_slice_of_strings(&self, vals: &[String]) -> Result<Geoid, GeoidError> {
        match self {
            GeoidType::State => {
                let arr = as_usizes(vals)?;
                if arr.len() != 1 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 1,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::State(fips::State(arr[0])))
                }
            }
            GeoidType::County => {
                let arr = as_usizes(vals)?;
                if arr.len() != 2 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 2,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::County(fips::State(arr[0]), fips::County(arr[1])))
                }
            }
            GeoidType::CountySubdivision => {
                let arr = as_usizes(vals)?;
                if arr.len() != 3 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 3,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::CountySubdivision(
                        fips::State(arr[0]),
                        fips::County(arr[1]),
                        fips::CountySubdivision(arr[2]),
                    ))
                }
            }
            GeoidType::Place => {
                let arr = as_usizes(vals)?;
                if arr.len() != 2 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 2,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::Place(fips::State(arr[0]), fips::Place(arr[1])))
                }
            }
            GeoidType::CensusTract => {
                let arr = as_usizes(vals)?;
                if arr.len() != 3 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 3,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::CensusTract(
                        fips::State(arr[0]),
                        fips::County(arr[1]),
                        fips::CensusTract(arr[2]),
                    ))
                }
            }
            GeoidType::BlockGroup => {
                let arr = as_usizes(vals)?;
                let arr_len = arr.len();
                if arr_len != 4 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 4,
                        found: arr_len,
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::BlockGroup(
                        fips::State(arr[0]),
                        fips::County(arr[1]),
                        fips::CensusTract(arr[2]),
                        fips::BlockGroup(arr[3]),
                    ))
                }
            }
            GeoidType::Block => {
                let arr = as_usizes(vals)?;
                if arr.len() != 4 {
                    Err(GeoidError::ColumnCountMismatch {
                        geoid_type: *self,
                        expected: 4,
                        found: arr.len(),
                        values: arr.into_iter().join(","),
                    })
                } else {
                    Ok(Geoid::Block(
                        fips::State(arr[0]),
                        fips::County(arr[1]),
                        fips::CensusTract(arr[2]),
                        fips::Block(vals[3].clone()),
                    ))
                }
            }
        }
    }
}

/// helper function to convert a slice of strings into u64s used to build fips::* values.
fn as_usizes(arr: &[String]) -> Result<Vec<u64>, GeoidError> {
    arr.iter()
        .map(|v| {
            v.parse::<u64>()
                .map_err(|source| GeoidError::InvalidNumericComponent {
                    value: v.clone(),
                    source,
                })
        })
        .collect::<Result<Vec<u64>, GeoidError>>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::identifier::HasGeoidString;

    #[test]
    fn block_geoid_preserves_leading_zeroes() {
        let value = "080310001000001";
        assert_eq!(
            GeoidType::Block
                .geoid_from_str(value)
                .unwrap()
                .geoid_string(),
            value
        );
    }
}
