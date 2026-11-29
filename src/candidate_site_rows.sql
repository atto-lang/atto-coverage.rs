SELECT ordinal,semantic_id,kind,symbol,file,line,column_no,covered
FROM cov_index_sites_v1 WHERE map_id=?1 ORDER BY ordinal LIMIT 100001
