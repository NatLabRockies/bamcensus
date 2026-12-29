/// Formats a Census geographic identifier as its canonical zero-padded string
/// (for example, `"08031"` for Denver County, Colorado, or `"03817"` for an
/// Urban Area), without the `<type>=` prefix included in [`std::fmt::Display`]
/// output.
pub trait HasGeoIdentifierString {
    fn geo_identifier_string(&self) -> String;
}
