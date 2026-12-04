//! Allocation-free aggregation of a sealed actor-incarnation cohort.
//! Caller establishes snapshot quiescence and authenticates the inventory
//! and receipts. This function checks declared identities, not provenance.
use super::Snapshot;

#[derive(Clone, Copy)]
pub struct ActorSnapshot<'a, const N: usize> {
    pub incarnation: u64,
    pub map: [u8; 32],
    pub session: [u8; 32],
    pub status: Snapshot,
    pub hits: &'a [u32; N],
}

/// Expected actor incarnation IDs must be strictly ascending and nonzero.
/// Receipts may arrive in any order. Caller owns scratch and output.
/// None rejects invalid or incomplete cohorts without changing output;
/// scratch contents are unspecified on failure. MAX is a loss sentinel,
/// including when an otherwise complete set sums to exactly MAX.
/// No allocation, host call or mutation of a counter bank is performed.
pub fn aggregate_actor_snapshots<const N: usize>(
    map: &[u8; 32],
    session: &[u8; 32],
    expected: &[u64],
    receipts: &[ActorSnapshot<'_, N>],
    seen: &mut [bool],
    out: &mut [u32; N],
) -> Option<Snapshot> {
    if N == 0 || expected.is_empty() || expected[0] == 0 ||
        expected.windows(2).any(|w| w[0] >= w[1]) ||
        expected.len() != receipts.len() || expected.len() != seen.len() {
        return None;
    }
    seen.fill(false);
    for r in receipts {
        let i = expected.binary_search(&r.incarnation).ok()?;
        if seen[i] || &r.map != map || &r.session != session ||
            r.status == Snapshot::Pending ||
            r.hits.contains(&u32::MAX) != (r.status == Snapshot::Saturated) {
            return None;
        }
        seen[i] = true;
    }
    out.fill(0);
    for r in receipts {
        for (dst, value) in out.iter_mut().zip(r.hits.iter()) {
            *dst = dst.saturating_add(*value);
        }
    }
    Some(if out.contains(&u32::MAX) { Snapshot::Saturated } else { Snapshot::Complete })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_width_boundary_vectors_and_all_permutations() {
        let map = [1; 32];
        let session = [2; 32];
        let expected = [1,2,3];
        let values = [0,1,u32::MAX-1,u32::MAX];
        let permutations = [[0,1,2],[0,2,1],[1,0,2],[1,2,0],[2,0,1],[2,1,0]];
        let mut seen = [false;3];
        let mut out = [0;2];
        for n in 0..4096 {
            let mut x = n;
            let mut hits = [[0;2];3];
            let mut sum = [0u64;2];
            for row in &mut hits {
                for (i,v) in row.iter_mut().enumerate() {
                    *v = values[x % 4]; x /= 4;
                    sum[i] += u64::from(*v);
                }
            }
            let rows: [ActorSnapshot<'_,2>;3] = core::array::from_fn(|i| ActorSnapshot {
                incarnation: expected[i], map, session,
                status: if hits[i].contains(&u32::MAX) { Snapshot::Saturated } else { Snapshot::Complete },
                hits: &hits[i],
            });
            let max = u64::from(u32::MAX);
            let status = if sum.iter().any(|&v| v >= max) { Snapshot::Saturated } else { Snapshot::Complete };
            for p in permutations {
                let receipts = p.map(|i| rows[i]);
                assert_eq!(aggregate_actor_snapshots(&map,&session,&expected,&receipts,&mut seen,&mut out),Some(status));
                assert_eq!(out,sum.map(|v|v.min(max) as u32));
            }
        }
    }

    #[test]
    fn malformed_cohort_leaves_output_untouched() {
        let map = [1;32];
        let session = [2;32];
        let expected = [1,2,3];
        let hit = [1,0];
        let saturated = [u32::MAX,0];
        let good = expected.map(|incarnation| ActorSnapshot {
            incarnation,map,session,status:Snapshot::Complete,hits:&hit,
        });
        let mut seen=[false;3];
        let mut out=[71,83];
        for i in 0..8 {
            let mut rows=good;
            let mut ids=expected;
            match i {
                0 => rows[2].incarnation=2,
                1 => rows[2].incarnation=4,
                2 => rows[2].map[0]=9,
                3 => rows[2].session[0]=9,
                4 => rows[2].status=Snapshot::Pending,
                5 => rows[2].hits=&saturated,
                6 => rows[2].status=Snapshot::Saturated,
                _ => ids[1]=1,
            }
            assert_eq!(aggregate_actor_snapshots(&map,&session,&ids,&rows,&mut seen,&mut out),None);
            assert_eq!(out,[71,83]);
        }
        assert_eq!(aggregate_actor_snapshots(&map,&session,&expected,&good[..2],&mut seen,&mut out),None);
        assert_eq!(out,[71,83]);
        assert_eq!(aggregate_actor_snapshots(&map,&session,&expected,&good,&mut seen[..2],&mut out),None);
        assert_eq!(out,[71,83]);
    }
}
