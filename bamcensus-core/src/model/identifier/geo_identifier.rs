use super::{
    fips, GeoIdentifierType, Geoid, HasGeoIdentifierString, HasGeoIdentifierType, HasGeoidString,
};
use crate::error::GeoIdentifierError;
use serde::{Deserialize, Serialize};
use std::fmt::Display;
use std::str::FromStr;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(try_from = "String", into = "String")]
pub enum GeoIdentifier {
    Geoid(Geoid),
    UrbanArea(fips::UrbanArea),
    Cbsa(fips::Cbsa),
    Csa(fips::Csa),
    Zcta(fips::ZipCodeTabulationArea),
}

impl From<Geoid> for GeoIdentifier {
    fn from(value: Geoid) -> Self {
        GeoIdentifier::Geoid(value)
    }
}

impl TryFrom<GeoIdentifier> for Geoid {
    type Error = GeoIdentifierError;

    fn try_from(value: GeoIdentifier) -> Result<Self, Self::Error> {
        match value {
            GeoIdentifier::Geoid(geoid) => Ok(geoid),
            other => Err(GeoIdentifierError::NotAGeoid {
                identifier_type: other.geo_identifier_type(),
            }),
        }
    }
}

impl TryFrom<&str> for GeoIdentifier {
    type Error = GeoIdentifierError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if let Some((prefix, raw_id)) = value.split_once('=') {
            let id_type = GeoIdentifierType::from_str(prefix)?;
            id_type.identifier_from_str(raw_id.trim())
        } else {
            Ok(GeoIdentifier::Geoid(Geoid::try_from(value)?))
        }
    }
}

impl TryFrom<String> for GeoIdentifier {
    type Error = GeoIdentifierError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::try_from(value.as_str())
    }
}

impl FromStr for GeoIdentifier {
    type Err = GeoIdentifierError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s)
    }
}

impl From<GeoIdentifier> for String {
    fn from(value: GeoIdentifier) -> Self {
        value.to_string()
    }
}

impl GeoIdentifier {
    pub fn as_geoid(&self) -> Option<&Geoid> {
        match self {
            GeoIdentifier::Geoid(geoid) => Some(geoid),
            _ => None,
        }
    }

    pub fn into_geoid(self) -> Option<Geoid> {
        match self {
            GeoIdentifier::Geoid(geoid) => Some(geoid),
            _ => None,
        }
    }
}

impl HasGeoIdentifierType for Geoid {
    fn geo_identifier_type(&self) -> GeoIdentifierType {
        self.geoid_type().into()
    }
}

impl HasGeoIdentifierType for GeoIdentifier {
    fn geo_identifier_type(&self) -> GeoIdentifierType {
        match self {
            GeoIdentifier::Geoid(geoid) => geoid.geoid_type().into(),
            GeoIdentifier::UrbanArea(_) => GeoIdentifierType::UrbanArea,
            GeoIdentifier::Cbsa(_) => GeoIdentifierType::Cbsa,
            GeoIdentifier::Csa(_) => GeoIdentifierType::Csa,
            GeoIdentifier::Zcta(_) => GeoIdentifierType::Zcta,
        }
    }
}

impl HasGeoIdentifierString for Geoid {
    fn geo_identifier_string(&self) -> String {
        self.geoid_string()
    }
}

impl HasGeoIdentifierString for GeoIdentifier {
    fn geo_identifier_string(&self) -> String {
        match self {
            GeoIdentifier::Geoid(geoid) => geoid.geoid_string(),
            GeoIdentifier::UrbanArea(ua) => ua.geo_identifier_string(),
            GeoIdentifier::Cbsa(cbsa) => cbsa.geo_identifier_string(),
            GeoIdentifier::Csa(csa) => csa.geo_identifier_string(),
            GeoIdentifier::Zcta(zcta) => zcta.geo_identifier_string(),
        }
    }
}

impl Display for GeoIdentifier {
    /// Formats the identifier with its type prefix (e.g. `"county=08031"` or `"urban_area=03817"`).
    /// To obtain the bare zero-padded code (`"08031"` or `"03817"`), use
    /// [`HasGeoIdentifierString::geo_identifier_string`].
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GeoIdentifier::Geoid(geoid) => write!(f, "{geoid}"),
            other => write!(
                f,
                "{}={}",
                other.geo_identifier_type(),
                other.geo_identifier_string()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::identifier::GeoidType;

    #[test]
    fn preserves_leading_zeroes_for_non_geoid_identifiers() {
        let ua = GeoIdentifierType::UrbanArea
            .identifier_from_str("00001")
            .unwrap();
        assert_eq!(ua, GeoIdentifier::UrbanArea(fips::UrbanArea(1)));
        assert_eq!(ua.geo_identifier_string(), "00001");
        assert_eq!(ua.to_string(), "urban_area=00001");

        let cbsa = GeoIdentifierType::Cbsa
            .identifier_from_str("01974")
            .unwrap();
        assert_eq!(cbsa.geo_identifier_string(), "01974");
        assert_eq!(cbsa.to_string(), "cbsa=01974");

        let csa = GeoIdentifierType::Csa.identifier_from_str("016").unwrap();
        assert_eq!(csa.geo_identifier_string(), "016");
        assert_eq!(csa.to_string(), "csa=016");

        let zcta = GeoIdentifierType::Zcta
            .identifier_from_str("02139")
            .unwrap();
        assert_eq!(zcta.geo_identifier_string(), "02139");
        assert_eq!(zcta.to_string(), "zcta=02139");
    }

    #[test]
    fn prefixed_parsing_disambiguates_county_and_urban_area_lengths() {
        let county = GeoIdentifier::try_from("08031").unwrap();
        assert_eq!(county.geo_identifier_type(), GeoIdentifierType::County);

        let prefixed_county = GeoIdentifier::try_from("county=08031").unwrap();
        assert_eq!(prefixed_county, county);

        let ua = GeoIdentifier::try_from("urban_area=08031").unwrap();
        assert_eq!(ua, GeoIdentifier::UrbanArea(fips::UrbanArea(8031)));
        assert_eq!(ua.geo_identifier_type(), GeoIdentifierType::UrbanArea);

        let cbsa = GeoIdentifier::try_from("cbsa=19740").unwrap();
        assert_eq!(cbsa, GeoIdentifier::Cbsa(fips::Cbsa(19740)));

        let csa = GeoIdentifier::try_from("csa=216").unwrap();
        assert_eq!(csa, GeoIdentifier::Csa(fips::Csa(216)));

        let zcta = GeoIdentifier::try_from("zcta=80202").unwrap();
        assert_eq!(
            zcta,
            GeoIdentifier::Zcta(fips::ZipCodeTabulationArea(80202))
        );
    }

    #[test]
    fn serde_roundtrip_works_for_geoid_and_non_geoid() {
        let cases = [
            GeoIdentifier::Geoid(Geoid::County(fips::State(8), fips::County(31))),
            GeoIdentifier::UrbanArea(fips::UrbanArea(3817)),
            GeoIdentifier::Cbsa(fips::Cbsa(19740)),
            GeoIdentifier::Csa(fips::Csa(216)),
            GeoIdentifier::Zcta(fips::ZipCodeTabulationArea(80202)),
        ];

        for id in cases {
            let json = serde_json::to_string(&id).unwrap();
            let decoded: GeoIdentifier = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, id);
        }
    }

    #[test]
    fn rejects_invalid_lengths_and_non_geoid_conversions() {
        assert!(GeoIdentifierType::UrbanArea
            .identifier_from_str("1234")
            .is_err());
        assert!(GeoIdentifierType::Csa.identifier_from_str("12").is_err());
        assert!(GeoidType::try_from(GeoIdentifierType::UrbanArea).is_err());
        assert!(Geoid::try_from(GeoIdentifier::UrbanArea(fips::UrbanArea(1))).is_err());
    }
}
