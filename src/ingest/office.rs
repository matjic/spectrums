use anyhow::{Context, Result, bail, ensure};
use regex::Regex;

use crate::evidence::Evidence;

const URL: &str = "https://jayapal.house.gov/2024/03/18/jayapal-biggs-hoyle-armstrong-lead-bipartisan-letter-urging-fisa-702-standalone-bill-and-privacy-votes/";
const DATE: &str = "2024-03-18";

pub fn verify(bytes: &[u8], item: &Evidence) -> Result<()> {
    let (paragraph, attribution, anchors): (usize, &str, &[&str]) = match (
        item.event_id.as_str(),
        item.member_id.as_str(),
        item.speaker.as_str(),
    ) {
        ("office-2024-03-18-jayapal", "J000298", "Pramila Jayapal") => (
            2,
            "said jayapal",
            &[
                "overhauling section 702",
                "stopping unwarranted surveillance",
                "sensitive data at risk",
            ],
        ),
        ("office-2024-03-18-biggs", "B001302", "Andy Biggs") => (
            3,
            "said biggs.",
            &[
                "allow the full house to consider how best to end warrantless spying",
                "extend section 702 authorities without reform should be a nonstarter",
            ],
        ),
        _ => bail!("unreviewed office release attribution"),
    };
    ensure!(item.kind == "Office release", "wrong evidence kind");
    ensure!(item.url == URL, "unexpected office release URL");
    ensure!(item.date == DATE, "unexpected office release date");

    let html = std::str::from_utf8(bytes).context("office release is not UTF-8")?;
    let head = capture(html, r"(?is)<head(?:\s[^>]*)?>(.*?)</head>", "page head")?;
    let canonical = capture(
        head,
        r#"(?i)<link\s+rel="canonical"\s+href="([^"]+)""#,
        "canonical URL",
    )?;
    ensure!(
        canonical == item.url,
        "office release canonical URL does not match"
    );

    let article = capture(
        html,
        r"(?is)<article(?:\s[^>]*)?>(.*?)</article>",
        "article",
    )?;
    let publication = capture(
        article,
        r#"(?i)<time\s+pubdate="([^"]+)""#,
        "publication time",
    )?;
    let publication = chrono::DateTime::parse_from_rfc3339(publication)
        .context("invalid office release publication time")?;
    ensure!(
        publication.date_naive().to_string() == item.date,
        "office release publication date does not match"
    );

    let paragraphs = Regex::new(r#"(?is)<p\s+class="wp-block-paragraph"[^>]*>(.*?)</p>"#)?;
    let mut paragraphs = paragraphs
        .captures_iter(article)
        .map(|matched| matched.extract::<1>().1[0]);
    let opening = paragraphs
        .next()
        .context("missing office release opening paragraph")?;
    let statement = paragraphs
        .nth(paragraph - 2)
        .context("missing office release statement paragraph")?;
    let tags = Regex::new(r"<[^>]*>")?;
    let opening = normalize(opening, &tags);
    ensure!(
        [
            "pramila jayapal",
            "andy biggs",
            "bipartisan group",
            "attach reauthorization of section 702",
            "must-pass",
            "allow floor votes on crucial reforms"
        ]
        .iter()
        .all(|anchor| opening.contains(anchor)),
        "office release opening paragraph does not match"
    );

    let label = capture(
        statement,
        r"(?is)<strong(?:\s[^>]*)?>(.*?)</strong>",
        "speaker label",
    )?;
    ensure!(
        normalize(label, &tags) == attribution,
        "office release speaker label does not match"
    );
    let statement = normalize(statement, &tags);
    ensure!(
        anchors.iter().all(|anchor| statement.contains(anchor)),
        "office release statement text does not match"
    );
    Ok(())
}

fn capture<'a>(html: &'a str, pattern: &str, label: &str) -> Result<&'a str> {
    Regex::new(pattern)?
        .captures(html)
        .and_then(|matched| matched.get(1))
        .map(|matched| matched.as_str())
        .with_context(|| format!("missing office release {label}"))
}

fn normalize(html: &str, tags: &Regex) -> String {
    tags.replace_all(html, "")
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        format!(
            r#"<html><head><link rel="canonical" href="{URL}" /></head><body>
            <article><time pubdate="{DATE}T08:30:11-07:00"></time>
            <p class="wp-block-paragraph">Pramila Jayapal, Andy Biggs, and a bipartisan group oppose attempts to attach reauthorization of Section 702 to must-pass bills and seek to allow floor votes on crucial reforms.</p>
            <p class="wp-block-paragraph"><strong>said Jayapal</strong>. Overhauling Section 702 and stopping unwarranted surveillance protects sensitive data at risk.</p>
            <p class="wp-block-paragraph">Allow the full House to consider how best to end warrantless spying. Efforts to extend Section 702 authorities without reform should be a nonstarter,&nbsp;<strong>said Biggs.</strong></p>
            </article></body></html>"#
        )
    }

    fn items() -> Vec<Evidence> {
        csv::Reader::from_reader(include_bytes!("../../data/office.csv").as_slice())
            .deserialize()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn verifies_both_reviewed_statements() {
        for item in items() {
            verify(fixture().as_bytes(), &item).unwrap();
        }
    }

    #[test]
    fn rejects_wrong_source_date_or_speaker() {
        let item = items().remove(0);
        let html = fixture();
        for (original, replacement) in [
            (URL, "https://jayapal.house.gov/other/"),
            ("2024-03-18T", "2024-03-19T"),
            ("said Jayapal", "said Biggs"),
        ] {
            assert!(verify(html.replace(original, replacement).as_bytes(), &item).is_err());
        }
    }

    #[test]
    fn rejects_anchors_in_a_different_paragraph() {
        let item = items().remove(0);
        let html = fixture()
            .replace("sensitive data at risk", "private information")
            .replace(
                "Allow the full House",
                "Sensitive data at risk. Allow the full House",
            );
        assert!(verify(html.as_bytes(), &item).is_err());
    }
}
