use bamcensus_core::model::identifier::{GeoIdentifierType, GeoidType};
use serde::{Deserialize, Serialize};

/// represents everything about a TIGER/Lines shapefile needed to
/// download it and represent the result with bamcensus types.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct TigerResource {
    /// complete URI to a file location in the TIGER/LINES HTTP website
    pub uri: String,
    /// the geographic identifier type of the file contents. each row should have a column
    /// denoting the identifier value as a string that can be decoded using
    /// `GeoIdentifierType::identifier_from_str`.
    pub geoid_type: GeoIdentifierType,
    /// the file will contain a geographical data collection. the scope of
    /// that file depends on the TIGRIS year and target geoid hierarchy.
    /// for example, in 2010, county subdivisions are stored in files organized
    /// by state/state code, so their file scope would be State and the file itself
    /// would just be tagged by the state code.
    /// if file_scope is None, then the scope is "national", as in, there is one
    /// file for all values for this year.
    pub file_scope: Option<GeoidType>,
}

impl TigerResource {
    pub fn new(
        uri: String,
        geoid_type: GeoIdentifierType,
        file_scope: Option<GeoidType>,
    ) -> TigerResource {
        TigerResource {
            uri,
            geoid_type,
            file_scope,
        }
    }
}
