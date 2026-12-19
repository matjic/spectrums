use anyhow::{Context, bail, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Deserializer};
use std::collections::HashSet;

#[derive(Deserialize)]
struct Vote {
    congress: i32,
    session: i32,
    congress_year: i32,
    vote_number: i32,
    vote_date: String,
    vote_question_text: String,
    vote_result: String,
    #[serde(default)]
    vote_document_text: String,
    #[serde(default)]
    vote_title: String,
    #[serde(default)]
    document: Vec<Document>,
    #[serde(default)]
    amendment: Vec<Amendment>,
    count: Count,
    members: Members,
}
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    document_name: String,
}
#[derive(Deserialize)]
struct Amendment {
    #[serde(default)]
    amendment_number: String,
}
#[derive(Deserialize)]
struct Count {
    #[serde(deserialize_with = "deserialize_count")]
    yeas: usize,
    #[serde(deserialize_with = "deserialize_count")]
    nays: usize,
    #[serde(default, deserialize_with = "deserialize_count")]
    present: usize,
    #[serde(default, deserialize_with = "deserialize_count")]
    absent: usize,
}

fn deserialize_count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<usize, D::Error> {
    let value = String::deserialize(deserializer)?;
    let value = value.trim();
    if value.is_empty() {
        Ok(0)
    } else {
        value.parse().map_err(serde::de::Error::custom)
    }
}
#[derive(Deserialize)]
struct Members {
    #[serde(rename = "member")]
    members: Vec<Member>,
}
#[derive(Deserialize)]
struct Member {
    lis_member_id: String,
    member_full: String,
    party: String,
    state: String,
    vote_cast: String,
}
fn optional(s: String) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        None
    } else {
        Some(s.to_owned())
    }
}

// En bloc nominations alternate document and amendment elements for one roll.
fn identifiers(values: impl Iterator<Item = String>) -> Option<String> {
    let mut seen = HashSet::new();
    let ids: Vec<_> = values
        .filter_map(optional)
        .filter(|id| seen.insert(id.clone()))
        .collect();
    optional(ids.join(", "))
}

pub fn parse(bytes: &[u8], year: i32, number: i32) -> anyhow::Result<super::Roll> {
    let v: Vote = quick_xml::de::from_reader(bytes).context("invalid Senate roll call XML")?;
    ensure!((1789..=9999).contains(&year), "invalid year");
    let congress = (year - 1789) / 2 + 1;
    let session = (year - 1789) % 2 + 1;
    ensure!(
        v.congress == congress
            && v.session == session
            && v.congress_year == year
            && v.vote_number == number,
        "Senate roll call identity mismatch"
    );
    let date_text = v.vote_date.split(',').take(2).collect::<Vec<_>>().join(",");
    let date = NaiveDate::parse_from_str(date_text.trim(), "%B %e, %Y")
        .context("invalid Senate vote date")?;
    use chrono::Datelike;
    ensure!(
        date.year() == year || (session == 2 && date.year() == year + 1 && date.ordinal() <= 3),
        "Senate vote year mismatch"
    );
    ensure!(
        !v.vote_question_text.trim().is_empty() && !v.vote_result.trim().is_empty(),
        "missing Senate vote question or result"
    );
    let mut ids = HashSet::new();
    let mut totals = [0usize; 4];
    let mut casts = Vec::new();
    for m in v.members.members {
        ensure!(
            !m.lis_member_id.trim().is_empty() && ids.insert(m.lis_member_id.trim().to_owned()),
            "missing or duplicate Senate member ID"
        );
        ensure!(
            !m.member_full.trim().is_empty()
                && !m.party.trim().is_empty()
                && !m.state.trim().is_empty(),
            "missing Senate member details"
        );
        let choice = m.vote_cast.trim();
        let index = match choice {
            "Yea" | "Guilty" => 0,
            "Nay" | "Not Guilty" => 1,
            "Present" | "Present, Giving Live Pair" => 2,
            "Not Voting" => 3,
            _ => bail!("invalid Senate vote choice"),
        };
        totals[index] += 1;
        casts.push(super::Cast {
            source_id: m.lis_member_id.trim().into(),
            name: m.member_full.trim().into(),
            party: m.party.trim().into(),
            state: m.state.trim().into(),
            choice: choice.into(),
        });
    }
    ensure!(
        tally_matches(
            year,
            number,
            totals,
            [v.count.yeas, v.count.nays, v.count.present, v.count.absent]
        ) && !casts.is_empty(),
        "Senate vote tally mismatch"
    );
    Ok(super::Roll {
        chamber: "senate".into(),
        congress,
        session,
        number,
        date: date.to_string(),
        question: v.vote_question_text.trim().into(),
        result: v.vote_result.trim().into(),
        measure: identifiers(v.document.into_iter().map(|d| d.document_name)),
        amendment: identifiers(v.amendment.into_iter().map(|a| a.amendment_number)),
        description: optional(if v.vote_document_text.trim().is_empty() {
            v.vote_title
        } else {
            v.vote_document_text
        }),
        casts,
    })
}

pub(super) fn tally_matches(
    year: i32,
    number: i32,
    actual: [usize; 4],
    expected: [usize; 4],
) -> bool {
    // The Senate lists all 100 members as Not Voting on this motion and reports zeroes.
    actual == expected
        || (year == 2020 && number == 216 && expected == [0; 4] && actual == [0, 0, 0, 100])
}

#[cfg(test)]
mod tests {
    use super::*;
    const XML: &str = include_str!("../../tests/fixtures/senate.xml");
    #[test]
    fn parses_motion_not_title() {
        let r = parse(XML.as_bytes(), 2024, 154).unwrap();
        assert_eq!(r.question, "On the Motion (Motion to Concur)");
        assert_eq!(r.description.as_deref(), Some("A motion"));
        assert_eq!(r.measure.as_deref(), Some("H.R. 1"));
        assert_eq!(r.amendment.as_deref(), Some("123"));
    }
    #[test]
    fn counts_live_pairs_as_present() {
        let xml = XML
            .replace(
                "<vote_cast>Yea</vote_cast>",
                "<vote_cast>Present, Giving Live Pair</vote_cast>",
            )
            .replace("<yeas>1</yeas>", "<yeas>0</yeas>")
            .replace("<present/>", "<present>1</present>");
        let roll = parse(xml.as_bytes(), 2024, 154).unwrap();
        assert_eq!(roll.casts[0].choice, "Present, Giving Live Pair");
    }
    #[test]
    fn en_bloc_nominations_are_one_roll() {
        let xml=XML.replace("H.R. 1","PN1").replace("<amendment_number>123</amendment_number>","<amendment_number/>").replace("<count>","<document><document_name>PN2</document_name></document><amendment><amendment_number/></amendment><count>");
        let roll = parse(xml.as_bytes(), 2024, 154).unwrap();
        assert_eq!(roll.casts.len(), 1);
        assert_eq!(roll.measure.as_deref(), Some("PN1, PN2"));
        assert_eq!(roll.amendment, None);
    }
    #[test]
    fn exception_is_limited_to_the_verified_motion() {
        assert!(tally_matches(2020, 216, [0, 0, 0, 100], [0; 4]));
        assert!(!tally_matches(2020, 217, [0, 0, 0, 100], [0; 4]));
        assert!(!tally_matches(2020, 216, [0, 0, 0, 99], [0; 4]));
        let xml = XML.replace(">Yea<", ">Guilty<");
        assert_eq!(
            parse(xml.as_bytes(), 2024, 154).unwrap().casts[0].choice,
            "Guilty"
        );
    }
    #[test]
    fn rejects_missing_choice_and_wrong_identity() {
        assert!(
            parse(
                XML.replace("<vote_cast>Yea</vote_cast>", "").as_bytes(),
                2024,
                154
            )
            .is_err()
        );
        assert!(parse(XML.as_bytes(), 2023, 154).is_err());
    }
}
