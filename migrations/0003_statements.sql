-- Speaker labels are extraction candidates, never automatic member assignments.
CREATE TABLE floor_turns (
    version_id bigint NOT NULL REFERENCES source_versions,
    ordinal integer NOT NULL CHECK (ordinal > 0),
    page text NOT NULL,
    speaker text NOT NULL,
    body text NOT NULL,
    PRIMARY KEY (version_id, ordinal)
);

-- A publication is a versioned manifest of selected paraphrases and source IDs.
CREATE TABLE statement_records (
    publication_id bigint NOT NULL REFERENCES source_versions,
    event_id text NOT NULL,
    source_version bigint NOT NULL REFERENCES source_versions,
    turn_ordinal integer,
    event_date date NOT NULL,
    kind text NOT NULL CHECK (kind IN ('Floor remarks','Office release')),
    member_id text NOT NULL,
    speaker text NOT NULL,
    summary text NOT NULL,
    locator text NOT NULL,
    url text NOT NULL CHECK (url LIKE 'https://%'),
    PRIMARY KEY (publication_id,event_id),
    FOREIGN KEY (source_version,turn_ordinal) REFERENCES floor_turns,
    CHECK ((kind = 'Floor remarks') = (turn_ordinal IS NOT NULL))
);
CREATE INDEX statement_lookup ON statement_records(member_id, event_date);
CREATE VIEW statements AS SELECT r.* FROM statement_records r
JOIN sources s ON s.version_id = r.publication_id;
