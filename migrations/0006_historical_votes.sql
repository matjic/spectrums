ALTER TABLE vote_indexes DROP CONSTRAINT vote_indexes_year_check;
ALTER TABLE vote_indexes ADD CONSTRAINT vote_indexes_year_check CHECK (year BETWEEN 2001 AND 2026);
