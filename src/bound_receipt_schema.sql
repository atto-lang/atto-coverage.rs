CREATE TABLE IF NOT EXISTS cov_run_bindings_v1(
 run_id TEXT NOT NULL PRIMARY KEY,
 map_id TEXT NOT NULL,
 test_sha256 TEXT NOT NULL CHECK(length(test_sha256)=64),
 inventory_sha256 TEXT NOT NULL CHECK(length(inventory_sha256)=64),
 artifact_sha256 TEXT NOT NULL CHECK(length(artifact_sha256)=64),
 FOREIGN KEY(run_id,map_id) REFERENCES cov_runs(run_id,map_id)
);
