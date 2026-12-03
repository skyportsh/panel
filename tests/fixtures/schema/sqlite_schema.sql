SELECT line FROM (
  SELECT m.name || '.' || p.name || ' ' || lower(p.type) || ' notnull=' || p."notnull" || ' default=' || coalesce(p.dflt_value, 'NULL') || ' pk=' || p.pk AS line
    FROM sqlite_master m, pragma_table_info(m.name) p
   WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%' AND m.name NOT IN ('migrations', 'refreshed_database')
  UNION ALL
  SELECT m.name || ' index ' || il.name || ' unique=' || il."unique" || ' origin=' || il.origin || ' cols='
         || (SELECT group_concat(name, ',') FROM (SELECT ii.name FROM pragma_index_info(il.name) ii ORDER BY ii.seqno)) AS line
    FROM sqlite_master m, pragma_index_list(m.name) il
   WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%' AND m.name NOT IN ('migrations', 'refreshed_database')
  UNION ALL
  SELECT c.tbl || '.' || c.col || ' check in(' || substr(c.rest, 1, instr(c.rest, ')') - 1) || ')' AS line
    FROM (SELECT t.tbl, t.col, substr(t.ddl, instr(t.ddl, t.pattern) + length(t.pattern)) AS rest
            FROM (SELECT m.name AS tbl, p.name AS col,
                         replace(replace(replace(m.sql, ' ', ''), char(10), ''), '`', '"') AS ddl,
                         '"' || p.name || '"varcharcheck("' || p.name || '"in(' AS pattern
                    FROM sqlite_master m, pragma_table_info(m.name) p
                   WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%' AND m.name NOT IN ('migrations', 'refreshed_database')) t
           WHERE instr(t.ddl, t.pattern) > 0) c
  UNION ALL
  SELECT m.name || ' fk ' || f."from" || ' -> ' || f."table" || '.' || coalesce(f."to", 'id') || ' on_delete=' || f.on_delete AS line
    FROM sqlite_master m, pragma_foreign_key_list(m.name) f
   WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%' AND m.name NOT IN ('migrations', 'refreshed_database')
) ORDER BY line
