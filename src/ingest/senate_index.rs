use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
struct VoteSummary {
    congress: i32,
    session: i32,
    congress_year: i32,
    votes: Votes,
}

#[derive(Deserialize)]
struct Votes {
    #[serde(rename = "vote", default)]
    entries: Vec<Vote>,
}

#[derive(Deserialize)]
struct Vote {
    vote_number: i32,
}

/// Fetch the official Senate LIS index for the session and return its roll numbers.
pub async fn numbers(client: &reqwest::Client, year: i32) -> Result<Vec<i32>> {
    ensure!((1789..=9999).contains(&year), "invalid year");
    let congress = (year - 1789) / 2 + 1;
    let session = (year - 1789) % 2 + 1;
    let url = format!(
        "https://www.senate.gov/legislative/LIS/roll_call_lists/vote_menu_{congress}_{session}.xml"
    );
    let bytes = super::fetch::get(client, &url)
        .await
        .with_context(|| format!("fetch Senate roll index for {year}"))?;
    parse(&bytes, year, congress, session)
}

fn parse(bytes: &[u8], year: i32, congress: i32, session: i32) -> Result<Vec<i32>> {
    let index: VoteSummary =
        quick_xml::de::from_reader(bytes).context("invalid Senate roll index XML")?;
    ensure!(
        index.congress_year == year && index.congress == congress && index.session == session,
        "Senate roll index identity mismatch"
    );
    let mut numbers: Vec<_> = index
        .votes
        .entries
        .into_iter()
        .map(|vote| vote.vote_number)
        .collect();
    ensure!(
        numbers.iter().all(|&number| number > 0),
        "invalid Senate roll number in index"
    );
    numbers.sort_unstable();
    numbers.dedup();
    Ok(numbers)
}

#[cfg(test)]
mod tests {
    use super::parse;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<vote_summary>
  <congress>119</congress>
  <session>2</session>
  <congress_year>2026</congress_year>
  <votes>
    <vote><vote_number>00003</vote_number><issue>PN1</issue></vote>
    <vote><vote_number>00001</vote_number></vote>
    <vote><vote_number>00003</vote_number></vote>
  </votes>
</vote_summary>"#;

    #[test]
    fn returns_sorted_unique_roll_numbers_without_filling_gaps() {
        assert_eq!(parse(XML.as_bytes(), 2026, 119, 2).unwrap(), vec![1, 3]);
    }

    #[test]
    fn rejects_mismatched_index_identity() {
        assert!(parse(XML.as_bytes(), 2025, 119, 1).is_err());
    }

    #[test]
    fn rejects_invalid_roll_numbers() {
        let invalid = XML.replace("00003", "00000");
        assert!(parse(invalid.as_bytes(), 2026, 119, 2).is_err());
    }
}
