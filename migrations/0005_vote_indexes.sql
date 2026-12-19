CREATE TABLE vote_indexes (
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    year integer NOT NULL CHECK (year BETWEEN 2023 AND 2026),
    numbers integer[] NOT NULL CHECK (cardinality(numbers) > 0),
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(chamber,year)
);
