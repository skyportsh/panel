SELECT line FROM (
  SELECT c.table_name || '.' || c.column_name || ' ' || c.data_type || coalesce('(' || c.character_maximum_length || ')', '')
         || ' null=' || c.is_nullable || ' default=' || coalesce(c.column_default, 'NULL') AS line
    FROM information_schema.columns c
   WHERE c.table_schema = 'public' AND c.table_name <> 'migrations'
  UNION ALL
  SELECT tablename || ' ' || regexp_replace(indexdef, '^CREATE (UNIQUE )?INDEX \S+ ON public\.\S+ USING ', 'index \1') || ' name=' || indexname
    FROM pg_indexes WHERE schemaname = 'public' AND tablename <> 'migrations'
  UNION ALL
  SELECT conrelid::regclass::text || ' ' || conname || ' ' || pg_get_constraintdef(oid)
    FROM pg_constraint WHERE connamespace = 'public'::regnamespace AND conrelid::regclass::text <> 'migrations'
) schema_lines ORDER BY line;
