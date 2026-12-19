CREATE TABLE party_counts (
    version_id bigint NOT NULL REFERENCES roll_records,
    party text NOT NULL,
    yes_count integer NOT NULL,
    no_count integer NOT NULL,
    PRIMARY KEY(version_id,party)
);
CREATE VIEW party_totals AS
SELECT version_id, bloc AS party,
    count(*) FILTER(WHERE vote IN ('yea','aye'))::int AS yes_count,
    count(*) FILTER(WHERE vote IN ('nay','no'))::int AS no_count
FROM (SELECT version_id, lower(trim(choice)) AS vote,
    CASE WHEN lower(trim(party)) IN ('d','democrat','democratic') THEN 'D'
         WHEN lower(trim(party)) IN ('r','republican') THEN 'R' END AS bloc
    FROM cast_records) c
WHERE bloc IS NOT NULL GROUP BY version_id,bloc;
INSERT INTO party_counts SELECT * FROM party_totals;

CREATE TABLE bill_records (
    id text PRIMARY KEY,
    title text NOT NULL,
    area text,
    subjects text[] NOT NULL,
    summary text,
    locator text NOT NULL,
    sha256 text NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE roll_bills (
    version_id bigint PRIMARY KEY REFERENCES roll_records,
    bill_id text NOT NULL
);
CREATE INDEX roll_bills_bill ON roll_bills(bill_id);
