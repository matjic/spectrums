-- A secondary index must never satisfy a request for an official index refresh.
CREATE TABLE bulk_indexes (
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    year integer NOT NULL CHECK (year BETWEEN 2001 AND 2022),
    numbers integer[] NOT NULL CHECK (cardinality(numbers) > 0),
    metadata_version bigint NOT NULL REFERENCES source_versions,
    PRIMARY KEY(chamber,year)
);
CREATE VIEW coverage_indexes AS
SELECT chamber,year,numbers,checked_at,'official'::text AS origin FROM vote_indexes
UNION ALL
SELECT b.chamber,b.year,b.numbers,v.captured_at,'DataDawn'::text AS origin
FROM bulk_indexes b JOIN source_versions v ON v.id=b.metadata_version
WHERE NOT EXISTS (SELECT FROM vote_indexes i WHERE i.year=b.year AND i.chamber=b.chamber);
