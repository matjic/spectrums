CREATE TABLE leadership_records (
    version_id bigint NOT NULL, bioguide text NOT NULL,
    chamber text NOT NULL CHECK (chamber IN ('house','senate')),
    title text NOT NULL, start_date date NOT NULL, end_date date CHECK (end_date > start_date),
    UNIQUE NULLS NOT DISTINCT (version_id, bioguide, chamber, title, start_date, end_date),
    FOREIGN KEY (version_id, bioguide) REFERENCES member_records
);
CREATE TABLE leadership_supplements (
    bioguide text NOT NULL, chamber text NOT NULL, title text NOT NULL,
    start_date date NOT NULL, end_date date CHECK (end_date > start_date), url text NOT NULL,
    PRIMARY KEY (bioguide,chamber,title,start_date)
);
-- One roster lists two overlapping spans with identical starts. Preserve both in the raw records.
CREATE VIEW leadership_roles AS
 SELECT DISTINCT ON (bioguide,chamber,title,start_date) * FROM (
    SELECT * FROM leadership_supplements
    UNION ALL
    SELECT l.bioguide,l.chamber,l.title,l.start_date,l.end_date,v.locator
    FROM leadership_records l JOIN sources s USING(version_id) JOIN source_versions v ON v.id=s.version_id
    WHERE (l.bioguide,l.title,l.start_date) NOT IN (
      ('B000589','Speaker of the House',DATE '2015-01-06'),
      ('R000570','Speaker of the House',DATE '2015-10-28'),
      ('M001111','President Pro Tempore of the Senate',DATE '2021-01-03'))
 ) roles ORDER BY bioguide,chamber,title,start_date,end_date DESC NULLS FIRST;
CREATE TABLE committee_records (
    version_id bigint NOT NULL REFERENCES source_versions,
    bioguide text NOT NULL, congress integer NOT NULL, chamber text NOT NULL,
    code text NOT NULL, name text NOT NULL, role text NOT NULL,
    snapshot date NOT NULL, url text NOT NULL,
    PRIMARY KEY(version_id,bioguide,congress,code,chamber)
);
CREATE INDEX committee_member ON committee_records(bioguide);
CREATE VIEW committee_assignments AS SELECT c.* FROM committee_records c JOIN sources USING(version_id);
CREATE TABLE bill_neighbors (
    bill_id text REFERENCES bill_records(id), related_id text REFERENCES bill_records(id),
    score double precision NOT NULL, terms text[] NOT NULL,
    PRIMARY KEY(bill_id,related_id), CHECK(bill_id<>related_id)
);
