//! Advisory feature-grouped and unique-cause MC/DC observations.
//! No release-gate change. The producer must independently establish decision
//! membership, truth vector extraction, test identity and sample completeness.
use crate::{deny, Map, Result, Run, VERSION};
use std::collections::{BTreeMap, BTreeSet};

fn checked_run(map: &Map, run: &Run) -> Result<()> {
    if run.version != VERSION
        || run.map_id != map.id()?
        || run.hits.len() != map.sites.len()
        || !run.complete
        || !run.passed
        || run.lost_events != 0
        || run.hits.contains(&u32::MAX)
    {
        return deny("missing, mismatched or incomplete run evidence");
    }
    Ok(())
}

/// Counts for one clean run; no reachability or semantic qualification claim.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub observed: usize,
    pub inventory: usize,
}

pub fn feature_counts(map: &Map, run: &Run) -> Result<BTreeMap<String, Counts>> {
    checked_run(map, run)?;
    let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
    for (site, &hits) in map.sites.iter().zip(&run.hits) {
        let row = counts.entry(site.kind.clone()).or_default();
        row.inventory += 1;
        row.observed += usize::from(hits > 0);
    }
    Ok(counts)
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub values: u16,
    pub evaluated: u16,
    pub outcome: bool,
}

/// One witness pair per condition, in the asserted condition order.
/// Only fully evaluated vectors are admitted: no guessed short-circuit values.
/// A None witness is an unsatisfied observation, not an unreachable exemption.
pub fn unique_cause(
    map: &Map,
    run: &Run,
    decision: &str,
    conditions: &[&str],
    samples: &[Sample],
    samples_complete: bool,
) -> Result<Vec<Option<(u16, u16)>>> {
    checked_run(map, run)?;
    if !samples_complete || conditions.is_empty() || conditions.len() > 16 || samples.len() > 65_536 {
        return deny("incomplete or over-budget decision evidence");
    }
    let mut required = BTreeSet::new();
    if !required.insert(decision) || conditions.iter().any(|&id| !required.insert(id)) {
        return deny("duplicate decision or condition identity");
    }
    let sites: BTreeMap<&str, _> = map.sites.iter().zip(&run.hits)
        .filter(|(site, _)| required.contains(site.semantic_id.as_str()))
        .map(|(site, hits)| (site.semantic_id.as_str(), (site, *hits)))
        .collect();
    let Some((branch, hits)) = sites.get(decision) else {
        return deny("decision missing from map");
    };
    if branch.kind != "branch" || *hits == 0 {
        return deny("decision must be an observed branch site");
    }
    for id in conditions {
        let Some((site, hits)) = sites.get(id) else {
            return deny("condition missing from map");
        };
        if site.kind != "condition" || site.symbol != branch.symbol || site.file != branch.file || *hits == 0 {
            return deny("invalid or unobserved condition");
        }
    }
    let full = ((1u32 << conditions.len()) - 1) as u16;
    let mut table = BTreeMap::new();
    for sample in samples {
        if sample.evaluated != full || sample.values & !full != 0 {
            return deny("incomplete or invalid condition vector");
        }
        if let Some(old) = table.insert(sample.values, sample.outcome) {
            if old != sample.outcome {
                return deny("contradictory decision outcome");
            }
        }
    }
    let mut witnesses = vec![None; conditions.len()];
    for (i, witness) in witnesses.iter_mut().enumerate() {
        let bit = 1u16 << i;
        for (&values, &outcome) in &table {
            if values & bit == 0 {
                let other = values | bit;
                if table.get(&other).is_some_and(|v| *v != outcome) {
                    *witness = Some((values, other));
                    break;
                }
            }
        }
    }
    Ok(witnesses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Build, Site};

    fn fixture() -> (Map, Run) {
        let map = Map {
            version: VERSION,
            build: Build {
                source_tree: "fixture".into(),
                artifact_sha256: "a".repeat(64),
                compiler_sha256: "b".repeat(64),
                config_sha256: "c".repeat(64),
                static_manifest_sha256: None,
                backend: "rs".into(),
                target: "wasm32".into(),
            },
            sites: [("d", "branch"), ("a", "condition"), ("b", "condition"), ("c", "cleanup")]
                .into_iter().map(|(id, kind)| Site {
                    semantic_id: id.into(), kind: kind.into(), symbol: "f".into(),
                    file: "fixture.atto".into(), line: 1, column: 1,
                }).collect(),
        };
        let run = Run {
            version: VERSION,
            run_id: "run".into(), map_id: map.id().unwrap(), test_id: "test".into(),
            complete: true, passed: true, lost_events: 0,
            hits: vec![4, 4, 4, 0], assertions: vec![],
        };
        (map, run)
    }

    #[test]
    fn complete_truth_tables_match_independent_pair_oracle() {
        let (map, run) = fixture();
        for outcomes in 0u16..16 {
            for present in 0u16..16 {
                let samples: Vec<_> = (0..4).filter(|v| present & (1 << v) != 0)
                    .map(|v| Sample { values: v, evaluated: 3, outcome: outcomes & (1 << v) != 0 })
                    .collect();
                let witnesses = unique_cause(&map, &run, "d", &["a", "b"], &samples, true).unwrap();
                for (i, witness) in witnesses.iter().enumerate() {
                    let expected = samples.iter().any(|x| samples.iter().any(|y| {
                        x.outcome != y.outcome && (x.values ^ y.values) == 1 << i
                    }));
                    assert_eq!(witness.is_some(), expected);
                    if let Some((a, b)) = witness {
                        assert_eq!(a ^ b, 1 << i);
                        assert_ne!(outcomes & (1 << a) != 0, outcomes & (1 << b) != 0);
                    }
                }
            }
        }
    }

    #[test]
    fn rejects_missing_and_contradictory_evidence() {
        let (map, mut run) = fixture();
        let sample = Sample { values: 0, evaluated: 3, outcome: false };
        assert_eq!(feature_counts(&map, &run).unwrap()["cleanup"], Counts { observed: 0, inventory: 1 });
        assert!(unique_cause(&map, &run, "d", &["a", "a"], &[sample], true).is_err());
        assert!(unique_cause(&map, &run, "d", &["a", "b"], &[Sample { evaluated: 1, ..sample }], true).is_err());
        assert!(unique_cause(&map, &run, "d", &["a", "b"], &[sample, Sample { outcome: true, ..sample }], true).is_err());
        assert!(unique_cause(&map, &run, "d", &["a", "b"], &[sample], false).is_err());
        run.lost_events = 1;
        assert!(feature_counts(&map, &run).is_err());
        run.lost_events = 0;
        run.map_id = "f".repeat(64);
        assert!(feature_counts(&map, &run).is_err());
    }
}
