use crate::error::AcsError;
use crate::model::AcsType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Metadata for a single ACS API variable extracted from `variables.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AcsVariableMeta {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub concept: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default, rename = "predicateType")]
    pub predicate_type: Option<String>,
    #[serde(default, rename = "predicateOnly")]
    pub predicate_only: bool,
}

#[derive(Debug, Deserialize)]
struct RawVariablesResponse {
    variables: Option<BTreeMap<String, RawAcsVariableEntry>>,
}

#[derive(Debug, Deserialize)]
struct RawAcsVariableEntry {
    #[serde(default)]
    label: String,
    #[serde(default)]
    concept: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default, rename = "predicateType")]
    predicate_type: Option<String>,
    #[serde(default, rename = "predicateOnly")]
    predicate_only: bool,
    #[serde(default)]
    attributes: Option<String>,
}

/// Lookup-optimized registry of valid ACS variables for a specific `(year, acs_type)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcsVariableRegistry {
    pub version: u32,
    pub year: u64,
    pub acs_type: AcsType,
    pub variables: BTreeMap<String, AcsVariableMeta>,
}

impl AcsVariableRegistry {
    pub const CURRENT_INDEX_VERSION: u32 = 1;

    /// Parses a raw Census `variables.json` payload into a lookup-optimized [`AcsVariableRegistry`].
    pub fn from_census_json(
        year: u64,
        acs_type: AcsType,
        bytes: &[u8],
        url: &str,
    ) -> Result<Self, AcsError> {
        let raw: RawVariablesResponse =
            serde_json::from_slice(bytes).map_err(|source| AcsError::JsonParse {
                url: url.to_string(),
                source,
            })?;
        let raw_vars = raw
            .variables
            .ok_or_else(|| AcsError::MissingVariablesObject {
                url: url.to_string(),
            })?;

        let mut variables = BTreeMap::new();
        let mut derived_attributes: Vec<(String, AcsVariableMeta)> = Vec::new();

        for (name, entry) in raw_vars {
            let meta = AcsVariableMeta {
                label: entry.label,
                concept: entry.concept,
                group: entry.group,
                predicate_type: entry.predicate_type,
                predicate_only: entry.predicate_only,
            };

            if let Some(attrs) = entry.attributes {
                for attr in attrs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    derived_attributes.push((
                        attr.to_string(),
                        AcsVariableMeta {
                            label: format!("Attribute for {name}: {}", meta.label),
                            concept: meta.concept.clone(),
                            group: meta.group.clone(),
                            predicate_type: None,
                            predicate_only: false,
                        },
                    ));
                }
            }

            variables.insert(name, meta);
        }

        for (attr_name, attr_meta) in derived_attributes {
            variables.entry(attr_name).or_insert(attr_meta);
        }

        Ok(Self {
            version: Self::CURRENT_INDEX_VERSION,
            year,
            acs_type,
            variables,
        })
    }

    /// Returns `true` if `name` is a queryable `get=` variable (present and not `predicateOnly`).
    pub fn is_valid_get_variable(&self, name: &str) -> bool {
        self.variables
            .get(name)
            .is_some_and(|meta| !meta.predicate_only)
    }

    /// Returns metadata for `name` if it exists in the registry.
    pub fn get(&self, name: &str) -> Option<&AcsVariableMeta> {
        self.variables.get(name)
    }

    /// Validates all requested `get=` variable names against this registry.
    pub fn validate(&self, requested: &[String]) -> Result<(), AcsError> {
        if requested.is_empty() {
            return Err(AcsError::InvalidVariables {
                year: self.year,
                acs_type: self.acs_type,
                details: "get_query must contain at least one variable".to_string(),
            });
        }

        let mut problems = Vec::new();
        for var in requested {
            match self.variables.get(var.as_str()) {
                Some(meta) if !meta.predicate_only => {}
                Some(_) => {
                    problems.push(format!(
                        "'{var}' is a predicate-only parameter and cannot be requested in get="
                    ));
                }
                None => {
                    let suggestions = self.suggest_similar(var, 3);
                    if suggestions.is_empty() {
                        problems.push(format!("unknown variable '{var}'"));
                    } else {
                        problems.push(format!(
                            "unknown variable '{var}' (did you mean: {}?)",
                            suggestions.join(", ")
                        ));
                    }
                }
            }
        }

        if problems.is_empty() {
            Ok(())
        } else {
            Err(AcsError::InvalidVariables {
                year: self.year,
                acs_type: self.acs_type,
                details: problems.join("; "),
            })
        }
    }

    /// Searches queryable variables by case-insensitive substring match against name, label, or concept.
    pub fn search(&self, query: &str, limit: usize) -> Vec<(&str, &AcsVariableMeta)> {
        if limit == 0 {
            return Vec::new();
        }
        let needle = query.trim().to_ascii_lowercase();
        self.variables
            .iter()
            .filter(|(name, meta)| {
                if meta.predicate_only {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                name.to_ascii_lowercase().contains(&needle)
                    || meta.label.to_ascii_lowercase().contains(&needle)
                    || meta
                        .concept
                        .as_deref()
                        .is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
            })
            .take(limit)
            .map(|(name, meta)| (name.as_str(), meta))
            .collect()
    }

    fn suggest_similar(&self, target: &str, limit: usize) -> Vec<String> {
        let lower = target.to_ascii_lowercase();
        let prefix = target
            .split('_')
            .next()
            .unwrap_or(target)
            .to_ascii_lowercase();

        let mut matches: Vec<String> = self
            .variables
            .iter()
            .filter(|(name, meta)| {
                !meta.predicate_only
                    && (name.to_ascii_lowercase().starts_with(&lower)
                        || (!prefix.is_empty() && name.to_ascii_lowercase().starts_with(&prefix)))
            })
            .take(limit)
            .map(|(name, _)| name.clone())
            .collect();

        if matches.is_empty() && !lower.is_empty() {
            matches = self
                .variables
                .iter()
                .filter(|(name, meta)| {
                    !meta.predicate_only && name.to_ascii_lowercase().contains(&lower)
                })
                .take(limit)
                .map(|(name, _)| name.clone())
                .collect();
        }

        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_VARIABLES_JSON: &str = r#"{
      "variables": {
        "for": {
          "label": "Census API FIPS 'for' clause",
          "concept": "Census API Geography Specification",
          "predicateType": "fips-for",
          "group": "N/A",
          "predicateOnly": true
        },
        "in": {
          "label": "Census API FIPS 'in' clause",
          "concept": "Census API Geography Specification",
          "predicateType": "fips-in",
          "group": "N/A",
          "predicateOnly": true
        },
        "NAME": {
          "label": "Geographic Area Name",
          "concept": "Geography",
          "predicateType": "string",
          "group": "N/A"
        },
        "B01001_001E": {
          "label": "Estimate!!Total:",
          "concept": "Sex by Age",
          "predicateType": "int",
          "group": "B01001",
          "attributes": "B01001_001EA,B01001_001M,B01001_001MA"
        }
      }
    }"#;

    #[test]
    fn parses_variables_json_including_attributes_and_predicate_only() {
        let reg = AcsVariableRegistry::from_census_json(
            2023,
            AcsType::FiveYear,
            SAMPLE_VARIABLES_JSON.as_bytes(),
            "https://example.test/variables.json",
        )
        .unwrap();

        assert!(reg.is_valid_get_variable("NAME"));
        assert!(reg.is_valid_get_variable("B01001_001E"));
        assert!(reg.is_valid_get_variable("B01001_001M"));
        assert!(reg.is_valid_get_variable("B01001_001EA"));
        assert!(!reg.is_valid_get_variable("for"));
        assert!(!reg.is_valid_get_variable("in"));
        assert!(!reg.is_valid_get_variable("DOES_NOT_EXIST"));

        assert_eq!(
            reg.get("B01001_001E").unwrap().predicate_type.as_deref(),
            Some("int")
        );
        // Derived attributes must not inherit the parent estimate's predicate_type.
        assert_eq!(reg.get("B01001_001EA").unwrap().predicate_type, None);
        assert_eq!(reg.get("B01001_001M").unwrap().predicate_type, None);
        assert_eq!(reg.get("B01001_001MA").unwrap().predicate_type, None);
    }

    #[test]
    fn attribute_with_own_entry_keeps_its_own_predicate_type() {
        let json = r#"{
          "variables": {
            "B01001_001E": {
              "label": "Estimate!!Total:",
              "concept": "Sex by Age",
              "predicateType": "int",
              "group": "B01001",
              "attributes": "B01001_001EA,B01001_001M"
            },
            "B01001_001EA": {
              "label": "Annotation of Estimate!!Total:",
              "concept": "Sex by Age",
              "predicateType": "string",
              "group": "B01001"
            }
          }
        }"#;

        let reg = AcsVariableRegistry::from_census_json(
            2023,
            AcsType::FiveYear,
            json.as_bytes(),
            "https://example.test/variables.json",
        )
        .unwrap();

        assert_eq!(
            reg.get("B01001_001EA").unwrap().predicate_type.as_deref(),
            Some("string")
        );
        assert_eq!(reg.get("B01001_001M").unwrap().predicate_type, None);
    }

    #[test]
    fn validate_rejects_unknown_and_predicate_only_variables_with_suggestions() {
        let reg = AcsVariableRegistry::from_census_json(
            2023,
            AcsType::FiveYear,
            SAMPLE_VARIABLES_JSON.as_bytes(),
            "https://example.test/variables.json",
        )
        .unwrap();

        assert!(reg
            .validate(&[String::from("NAME"), String::from("B01001_001E")])
            .is_ok());

        let err = reg
            .validate(&[String::from("for"), String::from("B01001_999E")])
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("predicate-only"));
        assert!(msg.contains("B01001_999E"));
        assert!(msg.contains("B01001_001E"));
    }

    #[test]
    fn search_matches_name_label_and_concept_and_skips_predicate_only() {
        let reg = AcsVariableRegistry::from_census_json(
            2023,
            AcsType::FiveYear,
            SAMPLE_VARIABLES_JSON.as_bytes(),
            "https://example.test/variables.json",
        )
        .unwrap();

        let sex_hits = reg.search("sex by age", 10);
        assert!(sex_hits.iter().any(|(name, _)| *name == "B01001_001E"));

        let fips_hits = reg.search("fips", 10);
        assert!(fips_hits.is_empty());
    }
}
