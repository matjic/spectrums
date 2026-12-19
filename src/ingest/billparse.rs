use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use super::bill_ids;

pub(super) struct Bill {
    pub id: String,
    pub title: String,
    pub area: Option<String>,
    pub subjects: Vec<String>,
    pub summary: Option<String>,
}

#[derive(Deserialize)]
struct Status {
    bill: XmlBill,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct XmlBill {
    congress: i32,
    #[serde(alias = "billType", rename = "type")]
    kind: String,
    #[serde(alias = "billNumber")]
    number: u32,
    title: String,
    policy_area: Option<Named>,
    #[serde(default)]
    subjects: Subjects,
    #[serde(default)]
    summaries: Summaries,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subjects {
    policy_area: Option<Named>,
    #[serde(default)]
    legislative_subjects: SubjectList,
}

#[derive(Default, Deserialize)]
struct SubjectList {
    #[serde(default, rename = "item")]
    entries: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Summaries {
    #[serde(default, rename = "summary", alias = "item")]
    entries: Vec<Summary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    #[serde(default)]
    action_date: String,
    #[serde(default)]
    update_date: String,
    #[serde(default)]
    text: String,
    cdata: Option<SummaryText>,
}

#[derive(Deserialize)]
struct SummaryText {
    #[serde(default)]
    text: String,
}

pub(super) fn xml(bytes: &[u8]) -> Result<Bill> {
    let Status { bill } = quick_xml::de::from_reader(bytes).context("decode BILLSTATUS XML")?;
    let area = bill
        .policy_area
        .and_then(|entry| entry.name)
        .and_then(nonempty)
        .or_else(|| {
            bill.subjects
                .policy_area
                .and_then(|entry| entry.name)
                .and_then(nonempty)
        });
    let subjects = bill
        .subjects
        .legislative_subjects
        .entries
        .into_iter()
        .filter_map(|entry| entry.name.and_then(nonempty))
        .collect();
    let summary = bill
        .summaries
        .entries
        .into_iter()
        .filter_map(|entry| {
            let text = entry
                .cdata
                .and_then(|data| plain_text(&data.text))
                .or_else(|| plain_text(&entry.text))?;
            Some((entry.action_date, entry.update_date, text))
        })
        .max_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)))
        .map(|entry| entry.2);
    Ok(Bill {
        id: bill_id(bill.congress, &bill.kind, bill.number)?,
        title: nonempty(bill.title).context("missing bill title")?,
        area,
        subjects,
        summary,
    })
}

pub(super) fn json(bytes: &[u8]) -> Result<Bill> {
    let bill: Value = serde_json::from_slice(bytes).context("decode historical bill JSON")?;
    let integer = |name: &str| {
        bill[name]
            .as_u64()
            .or_else(|| bill[name].as_str()?.parse().ok())
            .with_context(|| format!("invalid bill {name}"))
    };
    let title = ["short_title", "official_title", "popular_title"]
        .into_iter()
        .find_map(|name| bill[name].as_str().and_then(nonempty))
        .context("missing bill title")?;
    Ok(Bill {
        id: bill_id(
            integer("congress")?.try_into()?,
            bill["bill_type"].as_str().context("missing bill type")?,
            integer("number")?.try_into()?,
        )?,
        title,
        area: bill["subjects_top_term"].as_str().and_then(nonempty),
        subjects: bill["subjects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().and_then(nonempty))
            .collect(),
        summary: bill["summary"]["text"].as_str().and_then(plain_text),
    })
}

fn bill_id(congress: i32, kind: &str, number: u32) -> Result<String> {
    anyhow::ensure!(
        !kind.bytes().any(|b| b.is_ascii_digit()),
        "invalid bill type"
    );
    bill_ids::identify(congress, &format!("{kind}{number}")).context("invalid bill identity")
}

fn nonempty(text: impl AsRef<str>) -> Option<String> {
    let text = text.as_ref().trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn plain_text(html: &str) -> Option<String> {
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<!--.*?-->|<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>")
            .unwrap()
    });
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)</?([a-z][a-z0-9:-]*)\b(?:[^"'<>]|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"&(?:#(?:[0-9]+|x[0-9a-fA-F]+)|[a-zA-Z][a-zA-Z0-9]*);").unwrap()
    });

    let visible = HIDDEN.replace_all(html, "");
    let visible = TAG.replace_all(&visible, |captures: &regex::Captures<'_>| {
        match captures[1].to_ascii_lowercase().as_str() {
            "b" | "em" | "i" | "strong" | "span" | "u" | "a" | "sup" | "sub" => "",
            _ => " ",
        }
    });
    let decoded = ENTITY.replace_all(&visible, |captures: &regex::Captures<'_>| {
        let raw = &captures[0];
        match raw {
            "&nbsp;" => " ".to_owned(),
            "&ndash;" => "–".to_owned(),
            "&mdash;" => "—".to_owned(),
            "&lsquo;" => "‘".to_owned(),
            "&rsquo;" => "’".to_owned(),
            "&ldquo;" => "“".to_owned(),
            "&rdquo;" => "”".to_owned(),
            "&hellip;" => "…".to_owned(),
            _ => quick_xml::escape::unescape(raw)
                .map(|value| value.into_owned())
                .unwrap_or_else(|_| raw.to_owned()),
        }
    });
    nonempty(decoded.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_latest_nonempty_summary_across_xml_encodings() -> Result<()> {
        let bill = xml(br#"<billStatus><bill>
            <congress>118</congress><type>HR</type><number>7888</number><title>Bill title</title>
            <summaries>
                <summary>
                    <actionDate>2024-04-09</actionDate>
                    <updateDate>2026-02-01T00:00:00Z</updateDate>
                    <text><![CDATA[<p>Introduced</p>]]></text>
                </summary>
                <summary>
                    <actionDate>2024-04-20</actionDate>
                    <cdata><text>&lt;p&gt;Public &lt;b&gt;law&lt;/b&gt;&amp;nbsp;&amp;amp; changes.&lt;/p&gt;</text></cdata>
                </summary>
                <summary>
                    <actionDate>2024-04-30</actionDate>
                    <text><![CDATA[<p>&nbsp;</p>]]></text>
                </summary>
            </summaries>
        </bill></billStatus>"#)?;
        assert_eq!(bill.id, "118-hr-7888");
        assert_eq!(bill.summary.as_deref(), Some("Public law & changes."));
        Ok(())
    }
}
