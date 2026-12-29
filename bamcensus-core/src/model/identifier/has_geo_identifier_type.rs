use super::geo_identifier_type::GeoIdentifierType;

pub trait HasGeoIdentifierType {
    fn geo_identifier_type(&self) -> GeoIdentifierType;
}
