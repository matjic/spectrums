-- A stable source key points at one accepted snapshot. Prior snapshots remain queryable.
CREATE TABLE source_versions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_key text NOT NULL,
    locator text NOT NULL,
    sha256 text NOT NULL CHECK (length(sha256) = 64),
    parser_version integer NOT NULL,
    captured_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    payload bytea NOT NULL,
    UNIQUE (source_key, locator, sha256, parser_version),
    UNIQUE (source_key, id)
);
CREATE TABLE sources (
    source_key text PRIMARY KEY,
    version_id bigint NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (source_key, version_id) REFERENCES source_versions(source_key, id)
);
CREATE TABLE member_records (
    version_id bigint NOT NULL REFERENCES source_versions,
    bioguide text NOT NULL,
    lis text,
    name text NOT NULL,
    PRIMARY KEY (version_id, bioguide),
    UNIQUE (version_id, lis)
);
CREATE TABLE term_records (
    version_id bigint NOT NULL,
    bioguide text NOT NULL,
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    start_date date NOT NULL,
    end_date date NOT NULL CHECK (end_date > start_date),
    state text NOT NULL,
    district integer,
    party text NOT NULL,
    PRIMARY KEY (version_id, bioguide, chamber, start_date),
    FOREIGN KEY (version_id, bioguide) REFERENCES member_records
);
CREATE TABLE roll_records (
    version_id bigint PRIMARY KEY REFERENCES source_versions,
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    congress integer NOT NULL,
    session integer NOT NULL CHECK (session IN (1,2)),
    number integer NOT NULL CHECK (number > 0),
    action_date date NOT NULL,
    question text NOT NULL,
    result text NOT NULL,
    measure text,
    amendment text,
    description text
);
CREATE TABLE cast_records (
    version_id bigint NOT NULL REFERENCES roll_records,
    source_id text NOT NULL,
    name text NOT NULL,
    party text NOT NULL,
    state text NOT NULL,
    choice text NOT NULL,
    PRIMARY KEY (version_id, source_id)
);
CREATE VIEW members AS SELECT m.* FROM member_records m JOIN sources USING(version_id);
CREATE VIEW member_terms AS SELECT t.* FROM term_records t JOIN sources USING(version_id);
CREATE VIEW rolls AS SELECT r.* FROM roll_records r JOIN sources USING(version_id);
-- Resolve at read time so a roll can arrive before its member roster.
CREATE VIEW casts AS
SELECT c.*, r.chamber, r.congress, r.session, r.number, m.bioguide
FROM cast_records c JOIN rolls r USING(version_id)
LEFT JOIN members m ON (r.chamber='house' AND c.source_id=m.bioguide)
                    OR (r.chamber='senate' AND c.source_id=m.lis);
