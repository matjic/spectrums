// The 107th House Clerk records predate the name-id attribute.
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use std::{collections::HashMap, sync::LazyLock};

#[derive(serde::Deserialize)]
struct Label {
    name: String,
    state: String,
    bioguide: String,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
}

static LABELS: LazyLock<HashMap<(String, String), Vec<Label>>> = LazyLock::new(|| {
    let mut labels = HashMap::new();
    let mut csv = csv::Reader::from_reader(include_bytes!("../../data/house-107.csv").as_slice());
    for row in csv.deserialize::<Label>() {
        let label = row.expect("valid embedded 107th House crosswalk");
        labels
            .entry((label.name.clone(), label.state.clone()))
            .or_insert_with(Vec::new)
            .push(label);
    }
    labels
});

pub(super) fn lookup(name: &str, state: &str, date: NaiveDate) -> Result<&'static str> {
    let rows = LABELS
        .get(&(name.trim().into(), state.trim().into()))
        .with_context(|| format!("unknown 107th House label {name:?}, {state} on {date}"))?;
    let mut matches = rows.iter().filter(|row| {
        row.start.is_none_or(|start| date >= start) && row.end.is_none_or(|end| date < end)
    });
    let id = &matches
        .next()
        .context("no eligible 107th House label")?
        .bioguide;
    ensure!(
        matches.next().is_none(),
        "ambiguous 107th House label {name}, {state}"
    );
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_successors_and_rejects_unmatched_labels() {
        let id = |date: &str| lookup("Shuster", "PA", date.parse().unwrap());
        assert_eq!(id("2001-01-03").unwrap(), "S000394");
        assert!(id("2001-04-12").is_err());
        assert_eq!(id("2001-06-01").unwrap(), "S001154");
        assert!(lookup("Shuster", "FL", "2001-01-03".parse().unwrap()).is_err());
        for rows in LABELS.values() {
            for row in rows {
                assert_eq!(row.bioguide.len(), 7);
                assert!(rows.len() == 1 || row.start.is_some() && row.end.is_some());
            }
        }
    }
}
