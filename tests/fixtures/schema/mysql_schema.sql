SELECT line FROM (
  SELECT CONCAT(c.table_name, '.', c.column_name, ' ', c.column_type, ' null=', c.is_nullable, ' default=', COALESCE(c.column_default, 'NULL'), ' extra=', c.extra, ' collation=', COALESCE(c.collation_name, '-')) AS line
    FROM information_schema.columns c
   WHERE c.table_schema = DATABASE() AND c.table_name <> 'migrations'
  UNION ALL
  SELECT CONCAT(s.table_name, ' index ', s.index_name, ' unique=', 1 - MIN(s.non_unique), ' cols=', GROUP_CONCAT(s.column_name ORDER BY s.seq_in_index))
    FROM information_schema.statistics s
   WHERE s.table_schema = DATABASE() AND s.table_name <> 'migrations'
   GROUP BY s.table_name, s.index_name
  UNION ALL
  SELECT CONCAT(k.table_name, ' fk ', k.constraint_name, ' ', k.column_name, ' -> ', k.referenced_table_name, '.', k.referenced_column_name, ' on_delete=', r.delete_rule)
    FROM information_schema.key_column_usage k
    JOIN information_schema.referential_constraints r
      ON r.constraint_schema = k.constraint_schema AND r.constraint_name = k.constraint_name
   WHERE k.table_schema = DATABASE() AND k.referenced_table_name IS NOT NULL
  UNION ALL
  SELECT CONCAT(t.table_name, ' table engine=', t.engine, ' collation=', t.table_collation)
    FROM information_schema.tables t WHERE t.table_schema = DATABASE() AND t.table_name <> 'migrations'
) schema_lines ORDER BY line;
