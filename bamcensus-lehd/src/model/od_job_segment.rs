use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt::Display;
use std::str::FromStr;

#[derive(Default, ValueEnum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "UPPERCASE")]
pub enum OdJobSegment {
    #[default]
    S000,
    SA01,
    SA02,
    SA03,
    SE01,
    SE02,
    SE03,
    SI01,
    SI02,
    SI03,
}

impl FromStr for OdJobSegment {
    type Err = crate::error::LehdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "S000" => Ok(Self::S000),
            "SA01" => Ok(Self::SA01),
            "SA02" => Ok(Self::SA02),
            "SA03" => Ok(Self::SA03),
            "SE01" => Ok(Self::SE01),
            "SE02" => Ok(Self::SE02),
            "SE03" => Ok(Self::SE03),
            "SI01" => Ok(Self::SI01),
            "SI02" => Ok(Self::SI02),
            "SI03" => Ok(Self::SI03),
            _ => Err(crate::error::LehdError::UnknownOdSegment {
                value: value.to_string(),
            }),
        }
    }
}

impl Display for OdJobSegment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl OdJobSegment {
    pub fn description(&self) -> String {
        match self {
            Self::S000 => String::from("Total number of jobs"),
            Self::SA01 => String::from("Number of jobs of workers age 29 or younger"),
            Self::SA02 => String::from("Number of jobs for workers age 30 to 54"),
            Self::SA03 => String::from("Number of jobs for workers age 55 or older"),
            Self::SE01 => String::from("Number of jobs with earnings $1250/month or less"),
            Self::SE02 => String::from("Number of jobs with earnings $1251/month to $3333/month"),
            Self::SE03 => String::from("Number of jobs with earnings greater than $3333/month"),
            Self::SI01 => String::from("Number of jobs in Goods Producing industry sectors"),
            Self::SI02 => String::from(
                "Number of jobs in Trade, Transportation, and Utilities industry sectors",
            ),
            Self::SI03 => String::from("Number of jobs in All Other Services industry sectors"),
        }
    }
}
