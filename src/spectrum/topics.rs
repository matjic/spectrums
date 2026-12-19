// CRS metadata belongs to the linked measure, including on amendment rolls.
use super::{App, ChamberQuery, FIRST, LAST, failure};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Filter {
    area: String,
    subjects: Vec<String>,
    all: bool,
}

impl Filter {
    pub(super) fn parse(input: Option<&str>) -> Result<Self, StatusCode> {
        let Some(text) = input else {
            return Ok(Self::default());
        };
        let mut f: Self = serde_json::from_str(text).map_err(|_| StatusCode::BAD_REQUEST)?;
        if f.subjects.len() > 32
            || f.area.len() > 512
            || f.subjects
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 512)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        f.area = f.area.trim().to_lowercase();
        f.subjects = f.subjects.iter().map(|s| s.trim().to_lowercase()).collect();
        f.subjects.sort();
        f.subjects.dedup();
        f.all &= f.subjects.len() > 1;
        Ok(f)
    }

    pub(super) fn active(&self) -> bool {
        !self.area.is_empty() || !self.subjects.is_empty()
    }

    pub(super) fn matches(&self, area: Option<&str>, subjects: &[String]) -> bool {
        if !self.area.is_empty() && !area.is_some_and(|a| a.to_lowercase() == self.area) {
            return false;
        }
        if self.subjects.is_empty() {
            return true;
        }
        let mut tags = subjects.iter().map(|s| s.to_lowercase());
        if self.all {
            let tags: std::collections::BTreeSet<_> = tags.collect();
            self.subjects.iter().all(|s| tags.contains(s))
        } else {
            tags.any(|s| self.subjects.binary_search(&s).is_ok())
        }
    }

    pub(super) fn included(
        &self,
        bills: &[super::Bill],
        period: i32,
        chamber: super::Chamber,
    ) -> Value {
        Value::Array(bills.iter().map(|bill| {
            let id = bill.details.as_ref().and_then(|d|d.bill_id.as_deref());
            json!({
                "year":bill.year, "number":bill.number, "url":bill.roll_url(period,chamber),
                "measure":bill.measure, "title":bill.title, "area":bill.area,
                "subjects":self.labels(&bill.subjects), "bill_id":id, "linked":bill.id.starts_with("roll-")
            })
        }).collect())
    }

    fn labels<'a>(&self, subjects: &'a [String]) -> Vec<&'a str> {
        subjects
            .iter()
            .filter(|s| self.subjects.binary_search(&s.to_lowercase()).is_ok())
            .map(String::as_str)
            .collect()
    }
}

// Count each linked measure once, even when it has many amendments. Index the
// subject strings once per chamber so the client can facet locally.
pub(super) async fn catalog(
    State((pool, _)): State<App>,
    Query(q): Query<ChamberQuery>,
) -> Result<Json<Value>, StatusCode> {
    let rows: Vec<(i32, Option<String>, Vec<String>)> = sqlx::query_as(
        "SELECT DISTINCT ON (r.congress,b.id) r.congress,b.area,b.subjects
         FROM rolls r JOIN roll_bills k USING(version_id) JOIN bill_records b ON b.id=k.bill_id
         WHERE r.chamber=$1 AND r.congress BETWEEN $2 AND $3 ORDER BY r.congress DESC,b.id",
    )
    .bind(q.chamber.as_str())
    .bind(FIRST)
    .bind(LAST)
    .fetch_all(&pool)
    .await
    .map_err(|e| failure(e.into()))?;
    let mut labels = Vec::new();
    let mut indices = BTreeMap::new();
    let mut measures = Vec::new();
    for (period, area, tags) in rows {
        let mut ids: Vec<_> = tags
            .into_iter()
            .map(|s| {
                *indices.entry(s.to_lowercase()).or_insert_with(|| {
                    labels.push(s);
                    labels.len() - 1
                })
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        measures.push((period, area, ids));
    }
    Ok(Json(json!({"subjects":labels,"measures":measures})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_terms_and_policy_area() {
        let any = Filter::parse(Some(
            r#"{"area":"Law","subjects":["Right of privacy","A, B"]}"#,
        ))
        .unwrap();
        assert!(any.matches(Some("LAW"), &["A, B".into()]));
        assert!(!any.matches(Some("Health"), &["A, B".into()]));
        assert!(!any.matches(Some("Law"), &["A".into()]));
        let all = Filter { all: true, ..any };
        assert!(!all.matches(Some("Law"), &["A, B".into(), "A, B".into()]));
        assert!(all.matches(Some("law"), &["A, B".into(), "Right of privacy".into()]));
        assert!(!all.matches(None, &[]));
        assert!(Filter::default().matches(None, &[]));
        assert_eq!(
            all,
            Filter::parse(Some(
                r#"{"area":"law","all":true,"subjects":["A, B","Right of privacy","A, B"]}"#
            ))
            .unwrap()
        );
        assert!(Filter::parse(Some(r#"{"subjects":[""]}"#)).is_err());
    }
}
