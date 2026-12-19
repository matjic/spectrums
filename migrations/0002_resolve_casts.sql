-- Match each ID namespace separately so large scans can use equality joins.
CREATE INDEX cast_source_idx ON cast_records (source_id,version_id);
CREATE OR REPLACE VIEW casts AS
SELECT c.*, r.chamber, r.congress, r.session, r.number, m.bioguide
FROM cast_records c JOIN rolls r USING(version_id)
LEFT JOIN (
    SELECT 'house' AS chamber, bioguide AS source_id, bioguide FROM members
    UNION ALL
    SELECT 'senate', lis, bioguide FROM members WHERE lis IS NOT NULL
) m ON m.chamber = r.chamber AND m.source_id = c.source_id;
