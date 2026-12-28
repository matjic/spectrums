-- The member source can lag opening-day votes. A returning member's old
-- term ending January 3 must not be mistaken for a newly confirmed term.
SELECT count(*)
FROM casts c JOIN rolls r USING (version_id)
WHERE c.congress = 120
  AND NOT EXISTS (
      SELECT 1 FROM member_terms t
      WHERE t.bioguide = c.bioguide AND t.chamber = c.chamber
        AND t.start_date <= r.action_date AND t.end_date >= r.action_date
        AND t.end_date > '2027-01-03'
  );
