use super::{Data, FIRST, diagnostics::diagnostics, eligible, vote_columns};
use crate::party_trends;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::HashSet;

// Reproduce the dated House trends publication independently of live archive coverage.
const SNAPSHOT_LAST: i32 = 119;

fn summarize(congress: i32, mut data: Data, ordinary: &HashSet<i64>) -> Result<Value> {
    let parties: Vec<_> = data
        .people
        .values()
        .map(|p| match p.party.as_str() {
            "D" => Some(false),
            "R" => Some(true),
            _ => None,
        })
        .collect();
    let plain = diagnostics(&data.bills, &vote_columns(&data), &parties, ordinary)?;
    let mut report = json!({
        "congress":congress,"members":data.people.len(),"bills":data.bills.len(),
        "party":party_trends::metrics(&data),"plain":plain,
    });
    // Keep the plotted membership fixed when excluding suspension motions.
    data.bills
        .retain(|bill| ordinary.contains(&bill.version_id));
    let ordinary_fit = diagnostics(&data.bills, &vote_columns(&data), &parties, ordinary)?;
    report["ordinary"] =
        json!({"bills":data.bills.len(),"party":party_trends::metrics(&data),"plain":ordinary_fit});
    Ok(report)
}

pub(crate) async fn trends(pool: &PgPool) -> Result<Vec<Value>> {
    let ordinary: HashSet<i64> = sqlx::query_scalar::<_, i64>(
        "SELECT version_id FROM rolls WHERE chamber='house' AND lower(trim(question))='on passage'",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let mut rows = vec![];
    for congress in FIRST..=SNAPSHOT_LAST {
        let data = eligible(pool, congress, super::Chamber::House).await?;
        let row = summarize(congress, data, &ordinary)
            .with_context(|| format!("analyze Congress {congress}"))?;
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_snapshot_has_complete_and_consistent_comparisons() {
        let rows: Vec<Value> =
            serde_json::from_str(include_str!("../../data/house-trends.json")).unwrap();
        assert_eq!(rows.len(), (SNAPSHOT_LAST - FIRST + 1) as usize);
        for (c, row) in (FIRST..=SNAPSHOT_LAST).zip(rows) {
            assert_eq!(row["congress"], c);
            assert!(row["bills"].as_i64().unwrap() >= row["ordinary"]["bills"].as_i64().unwrap());
            for sample in [&row, &row["ordinary"]] {
                let p = &sample["party"];
                let total = p["total"].as_f64().unwrap();
                let between = p["between"].as_f64().unwrap();
                assert!((between + p["within"].as_f64().unwrap() - total).abs() < 1e-10);
                assert!((between / total - p["between_share"].as_f64().unwrap()).abs() < 1e-10);
            }
            for model in [&row["plain"], &row["ordinary"]["plain"]] {
                assert_eq!(model["splits"], 7);
                for metric in ["stability", "variance", "party_r2", "suspension_share"] {
                    let values = model[metric].as_array().unwrap();
                    assert_eq!(values.len(), 3);
                    assert!(
                        values
                            .iter()
                            .all(|v| (0.0..=1.0).contains(&v.as_f64().unwrap()))
                    );
                }
                assert!(
                    model["variance"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .sum::<f64>()
                        <= 1.
                );
            }
        }
    }
}
