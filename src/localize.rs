//! Spectrum-based fault localization over exact-map coverage evidence.
//!
//! Given complete, loss-free runs of ONE map, each site gets
//!   e_f = failing runs that executed it, e_p = passing runs that executed it,
//!   n_f = failing runs that did not.
//! Formulas (F = failing runs, P = passing runs):
//!   ochiai    = e_f / sqrt(F * (e_f + e_p))
//!   tarantula = (e_f/F) / (e_f/F + e_p/P)          (needs P > 0)
//!   dstar     = e_f^2 / (e_p + n_f)                (DStar, * = 2; zero denominator -> ranked first)
//! Function scores are the maximum over their sites.
//!
//! Evidence class: INFERRED. A suspiciousness score ranks where to look; it is
//! not causation, and code never executed by any run gets no score.
//! Incomplete, lossy or saturated runs are excluded, and so are other maps.

use rusqlite::params;
use serde_json::{json, Value};

use crate::{Result, Store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula { Ochiai, Tarantula, DStar }

impl Formula {
    pub fn parse(s: &str) -> Result<Formula> {
        Ok(match s {
            "ochiai" => Formula::Ochiai,
            "tarantula" => Formula::Tarantula,
            "dstar" => Formula::DStar,
            _ => return Err("formula must be ochiai, tarantula or dstar".into()),
        })
    }
    fn name(self) -> &'static str {
        match self { Formula::Ochiai => "ochiai", Formula::Tarantula => "tarantula", Formula::DStar => "dstar" }
    }
}

/// Score one site. `None` = undefined for this spectrum (never executed by a failing run).
pub fn score(f: Formula, ef: u64, ep: u64, total_f: u64, total_p: u64) -> Option<f64> {
    if ef == 0 { return None; }
    let (ef_, ep_, tf, tp) = (ef as f64, ep as f64, total_f as f64, total_p as f64);
    match f {
        Formula::Ochiai => Some(ef_ / (tf * (ef_ + ep_)).sqrt()),
        Formula::Tarantula => {
            if total_p == 0 { return Some(1.0); }
            let (fr, pr) = (ef_ / tf, ep_ / tp);
            Some(fr / (fr + pr))
        }
        Formula::DStar => {
            let denom = ep_ + (tf - ef_);
            Some(if denom == 0.0 { f64::MAX } else { ef_ * ef_ / denom })
        }
    }
}

impl Store {
    /// Rank sites and functions of one exact map by suspiciousness.
    pub fn fault_localization(&self, map: &str, formula: Formula, limit: u32) -> Result<Value> {
        self.check_map(map)?;
        if !(1..=1000).contains(&limit) { return Err("invalid limit".into()); }
        let tx = self.conn.unchecked_transaction()?;
        let (total_f, total_p): (i64, i64) = tx.query_row(
            "SELECT COALESCE(SUM(passed=0),0), COALESCE(SUM(passed=1),0) FROM cov_runs WHERE map_id=?1 AND complete=1 AND lost_events='0'",
            [map], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let excluded: i64 = tx.query_row(
            "SELECT COUNT(*) FROM cov_runs WHERE map_id=?1 AND NOT (complete=1 AND lost_events='0')", [map], |r| r.get(0))?;
        if total_f == 0 {
            return Err("fault localization needs at least one complete failing run of this map".into());
        }
        let mut st = tx.prepare(
            "SELECT s.ordinal, s.semantic_id, s.kind, s.symbol, s.file, s.line,
                    COALESCE(SUM(CASE WHEN r.passed=0 THEN 1 ELSE 0 END),0) AS ef,
                    COALESCE(SUM(CASE WHEN r.passed=1 THEN 1 ELSE 0 END),0) AS ep
             FROM cov_sites s
             LEFT JOIN cov_hits h ON h.map_id=s.map_id AND h.ordinal=s.ordinal
             LEFT JOIN cov_runs r ON r.run_id=h.run_id AND r.map_id=h.map_id AND r.complete=1 AND r.lost_events='0'
             WHERE s.map_id=?1 GROUP BY s.ordinal ORDER BY s.ordinal")?;
        let rows = st.query_map(params![map], |r| Ok((
            r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?,
            r.get::<_, String>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?, r.get::<_, i64>(7)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(st);
        tx.commit()?;
        let mut sites: Vec<(f64, Value)> = Vec::new();
        let mut unscored = 0usize;
        let mut by_fn: std::collections::BTreeMap<String, (f64, String, i64)> = Default::default();
        for (ordinal, id, kind, symbol, file, line, ef, ep) in rows {
            match score(formula, ef as u64, ep as u64, total_f as u64, total_p as u64) {
                None => unscored += 1,
                Some(sc) => {
                    let e = by_fn.entry(symbol.clone()).or_insert((f64::MIN, id.clone(), line));
                    if sc > e.0 { *e = (sc, id.clone(), line); }
                    sites.push((sc, json!({"ordinal": ordinal, "semantic_id": id, "kind": kind, "symbol": symbol,
                        "file": file, "line": crate::known(line), "failing_runs_executing": ef, "passing_runs_executing": ep})));
                }
            }
        }
        let round = |x: f64| if x == f64::MAX { json!("max") } else { json!((x * 10000.0).round() / 10000.0) };
        sites.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut functions: Vec<(f64, Value)> = by_fn.into_iter()
            .map(|(f, (sc, id, line))| (sc, json!({"symbol": f, "score": round(sc), "most_suspicious_site": id, "line": crate::known(line)})))
            .collect();
        functions.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let total = sites.len();
        Ok(json!({
            "map_id": map, "formula": formula.name(), "evidence": "INFERRED",
            "failing_runs": total_f, "passing_runs": total_p, "excluded_incomplete_runs": excluded,
            "functions": functions.into_iter().take(limit as usize).map(|(_, v)| v).collect::<Vec<_>>(),
            "sites": sites.into_iter().take(limit as usize).map(|(sc, mut v)| { v["score"] = round(sc); v }).collect::<Vec<_>>(),
            "sites_scored": total, "sites_never_executed_by_a_failing_run": unscored,
            "truncated": total > limit as usize,
            "caveat": "suspiciousness ranks where to look; it is not causation. Unexecuted code is not scored and is not evidence of correctness.",
        }))
    }
}
