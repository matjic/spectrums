-- All recorded members, including independents and unresolved roster IDs.
-- A VP decision is separate from member casts. Never derive this from party_counts.
CREATE VIEW roll_tallies AS
SELECT version_id,
       count(*) FILTER (WHERE vote IN ('yea', 'aye', 'guilty')) AS member_ayes,
       count(*) FILTER (WHERE vote IN ('nay', 'no', 'not guilty')) AS member_noes
FROM (SELECT version_id, lower(trim(choice)) AS vote FROM cast_records) c
GROUP BY version_id;
