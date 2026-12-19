-- One immutable-source snapshot per historical chamber and Congress. The compact
-- cast vectors use Voteview codes, indexed by the stored roster in the same row.
CREATE TABLE voteview_periods (
    congress integer NOT NULL CHECK (congress BETWEEN 1 AND 106),
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    sources jsonb NOT NULL,
    imported_at timestamptz NOT NULL DEFAULT now(),
    roll_count integer NOT NULL CHECK (roll_count > 0),
    member_count integer NOT NULL CHECK (member_count > 0),
    snapshot bytea NOT NULL,
    alignment bytea NOT NULL,
    PRIMARY KEY (congress, chamber)
);
