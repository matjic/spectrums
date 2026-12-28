use std::collections::{HashMap, HashSet};

use sqlx::{PgConnection, PgPool, QueryBuilder};

const MAX_FEATURES: usize = 64;
const MAX_NEIGHBORS: usize = 5;
const MAX_SHARED_TERMS: usize = 4;

type Bill = (String, String, Option<String>);

struct Neighbor {
    source: usize,
    related: usize,
    score: f64,
    terms: Vec<String>,
}

pub async fn rebuild(pool: &PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    rebuild_in(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn rebuild_in(db: &mut PgConnection) -> anyhow::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('bill_neighbors'))")
        .execute(&mut *db)
        .await?;
    let bills: Vec<Bill> =
        sqlx::query_as("SELECT id, title, summary FROM bill_records ORDER BY id")
            .fetch_all(&mut *db)
            .await?;
    let neighbors = find_neighbors(&bills);
    sqlx::query("DELETE FROM bill_neighbors")
        .execute(&mut *db)
        .await?;
    for batch in neighbors.chunks(1_000) {
        let mut insert =
            QueryBuilder::new("INSERT INTO bill_neighbors (bill_id, related_id, score, terms) ");
        insert.push_values(batch, |mut row, item| {
            row.push_bind(&bills[item.source].0)
                .push_bind(&bills[item.related].0)
                .push_bind(item.score)
                .push_bind(&item.terms);
        });
        insert.build().execute(&mut *db).await?;
    }
    println!(
        "Indexed {} bills with {} related bill links",
        bills.len(),
        neighbors.len()
    );
    Ok(())
}

fn count_terms(text: &str, stopwords: &HashSet<&str>, counts: &mut HashMap<String, u32>) {
    let lowercase = text.to_lowercase();
    let mut previous = None;
    for word in lowercase.split(|c: char| !c.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        if word.len() < 3 || word.contains(|c: char| c.is_numeric()) || stopwords.contains(word) {
            previous = None;
            continue;
        }
        *counts.entry(word.to_owned()).or_default() += 1;
        if let Some(prior) = previous {
            *counts.entry(format!("{prior} {word}")).or_default() += 1;
        }
        previous = Some(word);
    }
}

fn find_neighbors(bills: &[Bill]) -> Vec<Neighbor> {
    let stopwords: HashSet<_> = ("about above across after again against all also among and any are         around before been being below both but can could did does doing down during each either         every few for from further had has have having here how into its just less like made many         may might more most must neither nor now off once one only onto other our out over per same         shall should since some such than that the their them then there these they this those         through too under until upon use used using very was were what when where whether which         while who why will with within without would you your act amended amendment amends bill         bills code congress congressional directs federal hereby includes including law laws         measure purposes provides provision provisions related requires resolution section states         title united establishes authorizes specifies sets modifies revises program programs")
        .split_whitespace()
        .collect();

    let mut vocabulary: HashMap<String, usize> = HashMap::new();
    let mut terms = Vec::new();
    let mut frequency = Vec::new();
    let mut documents = Vec::with_capacity(bills.len());
    for (_, title, summary) in bills {
        let mut counts = HashMap::new();
        count_terms(title, &stopwords, &mut counts);
        let mut summary_counts = HashMap::new();
        count_terms(
            summary.as_deref().unwrap_or_default(),
            &stopwords,
            &mut summary_counts,
        );
        for (term, count) in &mut counts {
            *count *= 3;
            *count += summary_counts.remove(term).unwrap_or_default();
        }
        counts.extend(summary_counts);
        let mut document = Vec::with_capacity(counts.len());
        for (term, count) in counts {
            let index = *vocabulary.entry(term.clone()).or_insert_with(|| {
                let index = terms.len();
                terms.push(term);
                frequency.push(0);
                index
            });
            frequency[index] += 1;
            document.push((index, count));
        }
        documents.push(document);
    }

    // Terms that occur once cannot supply shared evidence. The document-frequency
    // ceiling removes generic terms and bounds the work of each postings scan.
    let maximum_frequency = (bills.len() / 20).max(2);
    let mut postings = vec![Vec::new(); terms.len()];
    let mut features = Vec::with_capacity(bills.len());
    for (bill, document) in documents.into_iter().enumerate() {
        let mut weights: Vec<_> = document
            .into_iter()
            .filter_map(|(term, count)| {
                let df = frequency[term];
                (2..=maximum_frequency).contains(&df).then(|| {
                    let idf = ((bills.len() + 1) as f64 / (df + 1) as f64).ln() + 1.0;
                    let phrase_bonus = if terms[term].contains(' ') { 1.2 } else { 1.0 };
                    (term, (1.0 + f64::from(count).ln()) * idf * phrase_bonus)
                })
            })
            .collect();
        weights.sort_unstable_by(|(a, x), (b, y)| {
            y.total_cmp(x).then_with(|| terms[*a].cmp(&terms[*b]))
        });
        weights.truncate(MAX_FEATURES);
        let norm = weights
            .iter()
            .map(|(_, weight)| weight * weight)
            .sum::<f64>()
            .sqrt();
        for (term, weight) in &mut weights {
            *weight /= norm;
            postings[*term].push((bill, *weight));
        }
        features.push(weights);
    }

    let mut neighbors = Vec::new();
    let mut scores = vec![0.0_f64; bills.len()];
    let mut candidates = Vec::new();
    for (source, weights) in features.iter().enumerate() {
        for &(term, weight) in weights {
            for &(related, other) in &postings[term] {
                if related == source {
                    continue;
                }
                if scores[related] == 0.0 {
                    candidates.push(related);
                }
                scores[related] += weight * other;
            }
        }
        candidates
            .sort_unstable_by(|&a, &b| scores[b].total_cmp(&scores[a]).then_with(|| a.cmp(&b)));
        for &related in candidates.iter().take(MAX_NEIGHBORS) {
            let mut shared = Vec::new();
            for &(term, weight) in weights {
                if let Ok(index) = postings[term].binary_search_by_key(&related, |entry| entry.0) {
                    shared.push((term, weight * postings[term][index].1));
                }
            }
            shared.sort_unstable_by(|(a, x), (b, y)| {
                y.total_cmp(x).then_with(|| terms[*a].cmp(&terms[*b]))
            });
            neighbors.push(Neighbor {
                source,
                related,
                score: scores[related].min(1.0),
                terms: shared
                    .into_iter()
                    .take(MAX_SHARED_TERMS)
                    .map(|(term, _)| terms[term].clone())
                    .collect(),
            });
        }
        for related in candidates.drain(..) {
            scores[related] = 0.0;
        }
    }
    neighbors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_measures_with_shared_topics_across_congresses() {
        let bills = [
            (
                "hr1-115",
                "Coastal wetland restoration",
                Some("Salt marsh recovery"),
            ),
            ("s7-119", "Coastal wetland restoration", None),
            (
                "hr2-119",
                "Consumer credit reporting",
                Some("Credit bureau disclosures"),
            ),
            ("hr3-119", "A bill to amend the United States Code", None),
        ]
        .map(|(id, title, summary)| (id.into(), title.into(), summary.map(str::to_owned)));
        let neighbors = find_neighbors(&bills);
        assert_eq!(neighbors.len(), 2);
        assert_eq!((neighbors[0].source, neighbors[0].related), (0, 1));
        assert!(
            neighbors[0]
                .terms
                .iter()
                .any(|term| term == "coastal wetland")
        );
        assert!((neighbors[0].score - 1.0).abs() < 1e-10);
    }

    #[test]
    fn caps_output_and_resolves_ties_by_bill_order() {
        let mut bills = Vec::new();
        for index in 0..120 {
            bills.push((
                index.to_string(),
                if index < 6 {
                    "Coastal wetland"
                } else {
                    "Federal law"
                }
                .into(),
                None,
            ));
        }
        let neighbors = find_neighbors(&bills);
        assert_eq!(neighbors.len(), 30);
        assert!(neighbors.iter().all(|item| item.source != item.related));
        assert_eq!(
            neighbors
                .iter()
                .take(5)
                .map(|item| item.related)
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
    }
}
