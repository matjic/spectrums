use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Turn {
    pub page: String,
    pub speaker: String,
    pub text: String,
}

pub fn parse(bytes: &[u8], date: &str, first_page: &str) -> Result<Vec<Turn>> {
    let html = std::str::from_utf8(bytes).context("Congressional Record is not UTF-8")?;
    let (_, body) = html
        .split_once("<pre>")
        .context("missing Record text opening")?;
    let (body, _) = body
        .split_once("</pre>")
        .context("missing Record text closing")?;
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").context("invalid Record date")?;
    let date_suffix = format!("({})]", date.format("%A, %B %-d, %Y"));
    let mut lines = body.lines().map(str::trim_end);
    let header = lines
        .find(|line| !line.is_empty())
        .context("missing Record header")?;
    ensure!(
        header.starts_with("[Congressional Record Volume ") && header.ends_with(&date_suffix),
        "Record header does not match {date}"
    );
    ensure!(
        lines.next() == Some("[House]"),
        "Record is not a House granule"
    );
    let page_header = lines
        .next()
        .and_then(|line| {
            line.strip_prefix("[Pages ")
                .or_else(|| line.strip_prefix("[Page "))
        })
        .and_then(|line| line.strip_suffix(']'))
        .context("missing House page header")?;
    let (start, end) = page_header
        .split_once('-')
        .unwrap_or((page_header, page_header));
    ensure!(
        is_house_page(start) && is_house_page(end) && start == first_page,
        "Record does not start at {first_page}"
    );

    let mut turns = Vec::new();
    let mut active: Option<Turn> = None;
    let mut page = first_page;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("{time}") {
            continue;
        }
        if let Some(marker) = line
            .strip_prefix("[[Page ")
            .and_then(|line| line.strip_suffix("]]"))
        {
            ensure!(is_house_page(marker), "invalid House page marker {marker}");
            page = marker;
            continue;
        }
        if let Some(surname) = member_surname(line) {
            turns.extend(active.take());
            active = Some(Turn {
                page: page.to_owned(),
                speaker: surname.to_ascii_uppercase(),
                text: trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
            });
            continue;
        }
        if is_procedural(line) {
            turns.extend(active.take());
            continue;
        }
        if let Some(turn) = &mut active {
            for word in trimmed.split_whitespace() {
                turn.text.push(' ');
                turn.text.push_str(word);
            }
        }
    }
    turns.extend(active);
    Ok(turns)
}

fn is_house_page(page: &str) -> bool {
    page.strip_prefix('H').is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn member_surname(line: &str) -> Option<&str> {
    let line = line.strip_prefix("  ")?;
    let (honorific, label) = line.split_once(' ')?;
    if !matches!(honorific, "Mr." | "Mrs." | "Ms." | "Miss") {
        return None;
    }
    let (label, _) = label.split_once('.')?;
    let surname = label.split_once(" of ").map_or(label, |(name, _)| name);
    // Mixed-case names such as McCLINTOCK appear in speaker labels.
    let name_word = |word: &str| {
        word.starts_with(|ch: char| ch.is_ascii_uppercase())
            && word
                .chars()
                .all(|ch| ch.is_ascii_alphabetic() || matches!(ch, '\'' | '’' | '-'))
            && word.bytes().filter(u8::is_ascii_uppercase).count() >= 2
    };
    (!surname.is_empty() && surname.split(' ').all(name_word)).then_some(surname)
}

fn is_procedural(line: &str) -> bool {
    if line.starts_with("    ") {
        return true;
    }
    let Some(paragraph) = line.strip_prefix("  ") else {
        return false;
    };
    [
        "The CHAIR",
        "The Acting CHAIR",
        "The Deputy CHAIR",
        "The SPEAKER",
        "The Acting SPEAKER",
        "The Deputy SPEAKER",
        "The CLERK",
        "The READING CLERK",
        "The Clerk ",
        "The question was taken",
        "The vote was taken",
        "There was no objection",
        "A recorded vote was ordered",
        "So the amendment was ",
        "So the bill was ",
        "The amendment was agreed to",
        "The amendment was rejected",
        "Accordingly, the Committee rose",
    ]
    .iter()
    .any(|prefix| paragraph.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = "<html><pre>
[Congressional Record Volume 170, Number 63 (Friday, April 12, 2024)]
[House]
[Pages H2328-H2329]
  Mr. McCLINTOCK. Mr. Chair, I rise
[[Page H2329]]
today.
  Mr. Chair, thank you.
  The Acting CHAIR (Mr. Meuser). The member is recognized.
  Ms. LEE of Florida. I rise.
     Mr. JONES. This is inserted material.
  Mr. VAN DREW. Thank you.
                              {time}  0945
I yield back.
                             Recorded Vote
  The vote was taken.
</pre></html>";

    #[test]
    fn preserves_opening_page_and_excludes_other_speakers_and_insertions() {
        let turns = parse(RECORD.as_bytes(), "2024-04-12", "H2328").unwrap();
        let rows: Vec<_> = turns
            .iter()
            .map(|turn| {
                (
                    turn.page.as_str(),
                    turn.speaker.as_str(),
                    turn.text.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "H2328",
                    "MCCLINTOCK",
                    "Mr. McCLINTOCK. Mr. Chair, I rise today. Mr. Chair, thank you."
                ),
                ("H2329", "LEE", "Ms. LEE of Florida. I rise."),
                (
                    "H2329",
                    "VAN DREW",
                    "Mr. VAN DREW. Thank you. I yield back."
                ),
            ]
        );
    }

    #[test]
    fn rejects_mismatched_date_and_page() {
        assert!(parse(RECORD.as_bytes(), "2024-04-13", "H2328").is_err());
        assert!(parse(RECORD.as_bytes(), "2024-04-12", "H2329").is_err());
    }
}
