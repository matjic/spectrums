-- One immutable entry per decision. An edit is a new revision.
CREATE TABLE review_decisions (
    version_id bigint NOT NULL,
    ordinal integer NOT NULL,
    revision integer NOT NULL CHECK (revision > 0),
    reviewer text NOT NULL CHECK (length(trim(reviewer)) BETWEEN 1 AND 100),
    decided_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    status text NOT NULL CHECK (status IN ('approved','rejected','deferred','withdrawn')),
    member_id text,
    member_name text,
    summary text NOT NULL CHECK (length(summary) <= 1500),
    note text NOT NULL CHECK (length(note) <= 1000),
    PRIMARY KEY (version_id,ordinal,revision),
    FOREIGN KEY (version_id,ordinal) REFERENCES floor_turns,
    CHECK ((member_id IS NULL) = (member_name IS NULL)),
    CHECK (status <> 'approved' OR (member_id IS NOT NULL AND length(trim(summary)) > 0)),
    CHECK (status = 'approved' OR length(trim(note)) > 0)
);

CREATE VIEW latest_reviews AS
SELECT DISTINCT ON (version_id,ordinal) *
FROM review_decisions ORDER BY version_id,ordinal,revision DESC;

-- Keep every source version separate. A replacement text needs its own review.
CREATE VIEW review_queue AS
SELECT t.version_id,t.ordinal,t.speaker,t.page,t.body,v.locator AS url,v.sha256,
       substring(v.locator FROM '/pkg/CREC-([0-9]{4}-[0-9]{2}-[0-9]{2})/') AS event_date,
       coalesce(r.status,'pending') AS status, coalesce(r.revision,0) AS revision,
       r.member_id,r.member_name,r.summary,r.note
FROM floor_turns t
JOIN sources s USING(version_id)
JOIN source_versions v ON v.id=t.version_id
LEFT JOIN latest_reviews r USING(version_id,ordinal)
WHERE v.locator LIKE 'https://www.govinfo.gov/content/pkg/CREC-%'
AND NOT EXISTS (SELECT 1 FROM statements st WHERE st.source_version=t.version_id
                AND st.turn_ordinal=t.ordinal);

CREATE VIEW editorial_statements AS
SELECT 'review-' || version_id || '-' || ordinal AS event_id,
       event_date::date AS event_date, 'Floor remarks'::text AS kind, member_id,
       member_name AS speaker, summary, 'Congressional Record, p. ' || page AS locator,
       url, version_id AS source_version, revision
FROM review_queue WHERE status='approved';
