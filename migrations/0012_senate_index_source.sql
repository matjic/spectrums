-- Label the session index independently from the source of each stored roll.
ALTER TABLE vote_indexes ADD COLUMN origin text NOT NULL DEFAULT 'official'
    CHECK (origin = 'official' OR (origin = 'DataDawn' AND chamber = 'senate' AND year >= 2023));

CREATE OR REPLACE VIEW coverage_indexes AS
SELECT chamber,year,numbers,checked_at,origin FROM vote_indexes
UNION ALL
SELECT b.chamber,b.year,b.numbers,v.captured_at,'DataDawn'::text AS origin
FROM bulk_indexes b JOIN source_versions v ON v.id=b.metadata_version
WHERE NOT EXISTS (SELECT FROM vote_indexes i WHERE i.year=b.year AND i.chamber=b.chamber);
