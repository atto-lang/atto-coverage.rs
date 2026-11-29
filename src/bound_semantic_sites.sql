SELECT ordinal,semantic_id,kind,symbol,file,line,column_no FROM cov_sites WHERE map_id=?1 ORDER BY ordinal LIMIT 100001
