//! Portable pre-optimization obligation inventory and dense probe plan.
//! A compiler must independently enumerate semantic obligations and report
//! the actual lowered mapping. Matching metadata is not proof of probe execution.
use crate::{deny, Build, Map, Result, Site, VERSION};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub version: u32,
    pub source_tree: String,
    pub compiler_sha256: String,
    pub config_sha256: String,
    /// Optional AttoIndex digest from the same compilation; bound into the map identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_manifest_sha256: Option<String>,
    pub backend: String,
    pub target: String,
    pub sites: Vec<Site>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Probe {
    pub ordinal: u32,
    pub site: Site,
}

impl Inventory {
    fn map_for(&self, artifact_sha256: &str) -> Result<Map> {
        let mut map = Map {
            version: self.version,
            build: Build {
                source_tree: self.source_tree.clone(),
                artifact_sha256: artifact_sha256.into(),
                compiler_sha256: self.compiler_sha256.clone(),
                config_sha256: self.config_sha256.clone(),
                static_manifest_sha256: self.static_manifest_sha256.clone(),
                backend: self.backend.clone(),
                target: self.target.clone(),
            },
            sites: self.sites.clone(),
        };
        map.validate()?;
        // Stable across visitation order, but not across different site sets.
        map.sites.sort_unstable_by(|a,b| a.semantic_id.cmp(&b.semantic_id));
        Ok(map)
    }

    /// Assign probe ordinals before instrumentation. No artifact hash exists yet.
    pub fn plan(&self) -> Result<Vec<Probe>> {
        let map = self.map_for(&"0".repeat(64))?;
        Ok(map.sites.into_iter().enumerate().map(|(ordinal, site)| Probe {
            ordinal: ordinal as u32, site,
        }).collect())
    }

    /// Validate the map from actual lowering against the independent inventory.
    /// Every site and its ordinal must match; an omitted optimized-away edge
    /// fails here rather than shrinking the denominator. No exclusions in v1.
    pub fn verify_lowered_map(&self, lowered: &Map) -> Result<String> {
        if self.version != VERSION { return deny("unsupported inventory version"); }
        let expected = self.map_for(&lowered.build.artifact_sha256)?;
        let actual_id = lowered.id()?;
        if expected.id()? != actual_id {
            return deny("lowered map differs from canonical obligation inventory");
        }
        Ok(actual_id)
    }
}
