use std::collections::HashSet;

use anyhow::{Context, Result, bail, ensure};
use chrono::NaiveDate;
use serde::Deserialize;

use super::{Member, Term};

#[derive(Deserialize)]
struct Legislator {
    id: Option<Identifiers>,
    name: Option<Name>,
    terms: Vec<SourceTerm>,
}

#[derive(Deserialize)]
struct Identifiers {
    bioguide: Option<String>,
    lis: Option<String>,
}

#[derive(Deserialize)]
struct Name {
    first: Option<String>,
    last: Option<String>,
    official_full: Option<String>,
}

#[derive(Deserialize)]
struct SourceTerm {
    #[serde(rename = "type")]
    kind: Option<String>,
    start: String,
    end: String,
    state: Option<String>,
    district: Option<i32>,
    party: Option<String>,
}

pub fn parse(bytes: &[u8]) -> Result<Vec<Member>> {
    let records: Vec<Legislator> =
        serde_json::from_slice(bytes).context("invalid legislator JSON")?;
    let window_start = NaiveDate::from_ymd_opt(2001, 1, 3).unwrap();
    let window_end = NaiveDate::from_ymd_opt(super::LAST_SESSION_YEAR + 1, 1, 3).unwrap();
    let mut members = Vec::new();
    let mut bioguide_ids = HashSet::new();
    let mut lis_ids = HashSet::new();

    for (index, record) in records.into_iter().enumerate() {
        let mut terms = Vec::new();
        let mut term_keys = HashSet::new();
        for source in record.terms {
            let start = parse_date(&source.start)
                .with_context(|| format!("legislator record {} term start", index + 1))?;
            let end = parse_date(&source.end)
                .with_context(|| format!("legislator record {} term end", index + 1))?;
            ensure!(
                start < end,
                "legislator record {} has a term with non-increasing dates",
                index + 1
            );
            if start >= window_end || end <= window_start {
                continue;
            }

            let chamber = match source.kind.as_deref() {
                Some("rep") => "house",
                Some("sen") => "senate",
                _ => bail!("legislator record {} has an invalid term type", index + 1),
            };
            ensure!(
                term_keys.insert((chamber, start)),
                "legislator record {} has duplicate {chamber} terms starting {start}",
                index + 1
            );
            let state = required(source.state, "term state", index)?;
            let party = required(source.party, "term party", index)?;
            terms.push(Term {
                chamber: chamber.to_owned(),
                start_date: source.start,
                end_date: source.end,
                state,
                district: source.district,
                party,
            });
        }

        if terms.is_empty() {
            continue;
        }

        let id = record
            .id
            .with_context(|| format!("missing IDs for legislator record {}", index + 1))?;
        let bioguide = required(id.bioguide, "Bioguide ID", index)?;
        let bytes = bioguide.as_bytes();
        ensure!(
            bytes.len() == 7
                && bytes[0].is_ascii_uppercase()
                && bytes[1..].iter().all(u8::is_ascii_digit),
            "invalid Bioguide ID {bioguide}"
        );
        ensure!(
            bioguide_ids.insert(bioguide.clone()),
            "duplicate Bioguide ID {bioguide}"
        );

        if let Some(lis) = &id.lis {
            let bytes = lis.as_bytes();
            ensure!(
                bytes.len() == 4 && bytes[0] == b'S' && bytes[1..].iter().all(u8::is_ascii_digit),
                "invalid LIS ID {lis} for {bioguide}"
            );
            ensure!(lis_ids.insert(lis.clone()), "duplicate LIS ID {lis}");
        }

        let source_name = record
            .name
            .with_context(|| format!("missing name for {bioguide}"))?;
        let name = match source_name
            .official_full
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => name,
            None => format!(
                "{} {}",
                required(source_name.first, "first name", index)?,
                required(source_name.last, "last name", index)?
            ),
        };
        members.push(Member {
            bioguide,
            lis: id.lis,
            name,
            terms,
        });
    }
    Ok(members)
}

fn required(value: Option<String>, field: &str, index: usize) -> Result<String> {
    value
        .filter(|value| !value.trim().is_empty())
        .with_context(|| format!("missing {field} for legislator record {}", index + 1))
}

fn parse_date(value: &str) -> Result<NaiveDate> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .with_context(|| format!("invalid date {value:?}"))?;
    ensure!(
        date.to_string() == value && value.len() == 10,
        "invalid date {value:?}"
    );
    Ok(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/members.json");

    #[test]
    fn includes_only_terms_overlapping_the_ingest_window() {
        let members = parse(FIXTURE.as_bytes()).unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].name, "Alex Q. Example");
        assert_eq!(members[0].terms.len(), 1);
        assert_eq!(members[0].terms[0].chamber, "house");
        assert_eq!(members[0].terms[0].district, Some(0));
        assert_eq!(members[1].name, "Casey Example");
        assert_eq!(members[1].lis.as_deref(), Some("S123"));
        assert_eq!(members[1].terms[0].end_date, "2029-01-03");
    }

    #[test]
    fn includes_incoming_house_and_senate_members_and_returning_terms() {
        let roster = br#"[
            {"id":{"bioguide":"X000003"},"name":{"official_full":"New Representative"},
             "terms":[{"type":"rep","start":"2027-01-03","end":"2029-01-03",
                       "state":"AK","district":0,"party":"Independent"}]},
            {"id":{"bioguide":"X000004","lis":"S999"},"name":{"official_full":"New Senator"},
             "terms":[{"type":"rep","start":"2025-01-03","end":"2027-01-03",
                       "state":"OR","district":1,"party":"Democrat"},
                      {"type":"sen","start":"2027-01-03","end":"2033-01-03",
                       "state":"OR","party":"Democrat"}]}
        ]"#;
        let members = parse(roster).unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].bioguide, "X000003");
        assert_eq!(members[0].terms[0].district, Some(0));
        assert_eq!(members[1].lis.as_deref(), Some("S999"));
        assert_eq!(members[1].terms.len(), 2);
        assert_eq!(members[1].terms[0].chamber, "house");
        assert_eq!(members[1].terms[1].chamber, "senate");
        assert_eq!(members[1].terms[1].end_date, "2033-01-03");
    }

    #[test]
    fn rejects_invalid_dates_and_ids() {
        for (from, to) in [
            ("2025-01-03", "2025-02-30"),
            ("2025-01-03", "2022-12-31"),
            ("X000002", "x000002"),
            ("X000002", "X000001"),
            ("S123", "invalid"),
        ] {
            assert!(parse(FIXTURE.replacen(from, to, 1).as_bytes()).is_err());
        }
    }
}
