SELECT r.test_id,r.run_id,r.complete,r.passed,r.lost_events,b.test_sha256,b.inventory_sha256,b.artifact_sha256,
       (EXISTS(SELECT 1 FROM cov_hits h WHERE h.run_id=r.run_id AND h.map_id=r.map_id AND h.count=4294967295)
        OR EXISTS(SELECT 1 FROM cov_assertions a WHERE a.run_id=r.run_id AND a.map_id=r.map_id AND a.passed<>1))
FROM cov_runs r LEFT JOIN cov_run_bindings_v1 b ON b.run_id=r.run_id AND b.map_id=r.map_id
WHERE r.map_id=?1 ORDER BY r.test_id COLLATE BINARY,r.run_id COLLATE BINARY LIMIT 16385
