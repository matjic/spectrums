use crate::spectrum::{self, ChamberQuery, Data};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::Serialize;
pub fn routes() -> Router<spectrum::App> {
    Router::new().route(
        "/archive/spectrum/{congress}/neighbors/{id}",
        get(neighbors),
    )
}

async fn neighbors(
    State((pool, caches)): State<spectrum::App>,
    Path((congress, id)): Path<(i32, String)>,
    Query(ChamberQuery { chamber }): Query<ChamberQuery>,
) -> Result<Json<Neighbors>, StatusCode> {
    if !(spectrum::FIRST..=spectrum::LAST).contains(&congress) {
        return Err(StatusCode::NOT_FOUND);
    }
    let index = (congress - spectrum::FIRST) as usize;
    let cache = &caches[chamber as usize];
    let data = cache[index]
        .data
        .get_or_try_init(|| spectrum::eligible(&pool, congress, chamber))
        .await
        .map_err(|error| {
            eprintln!("Spectrum neighbors: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    compare(data, &id).map(Json).ok_or(StatusCode::NOT_FOUND)
}

#[derive(Serialize)]
struct Neighbors {
    rolls: usize,
    neighbors: Vec<Neighbor>,
}

#[derive(Serialize)]
struct Neighbor {
    id: String,
    name: String,
    party: String,
    state: String,
    agree: usize,
    shared: usize,
}

fn compare(data: &Data, id: &str) -> Option<Neighbors> {
    let selected = data.people.get(id)?;
    let mut neighbors = Vec::new();
    for (peer_id, peer) in &data.people {
        if peer.party == selected.party {
            continue;
        }
        let (mut shared, mut agree) = (0, 0);
        for bill in &data.bills {
            if let (Some((_, left)), Some((_, right))) = (
                selected.choices.get(&bill.version_id),
                peer.choices.get(&bill.version_id),
            ) {
                shared += 1;
                agree += usize::from(left == right);
            }
        }
        if shared != 0 {
            neighbors.push(Neighbor {
                id: peer_id.clone(),
                name: peer.name.clone(),
                party: peer.party.clone(),
                state: peer.state.clone(),
                agree,
                shared,
            });
        }
    }
    neighbors.sort_by(|a, b| {
        // Compare the fractions exactly, then favor greater overlap for ties.
        (b.agree * a.shared)
            .cmp(&(a.agree * b.shared))
            .then_with(|| b.shared.cmp(&a.shared))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    neighbors.truncate(10);
    Some(Neighbors {
        rolls: data.bills.len(),
        neighbors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Bill, Person};

    fn person(name: &str, party: &str, votes: &[(i64, bool)]) -> Person {
        let vote_party = match party {
            "D" => Some(false),
            "R" => Some(true),
            _ => None,
        };
        Person {
            name: name.into(),
            party: party.into(),
            state: "AA".into(),
            choices: votes
                .iter()
                .map(|&(roll, yes)| (roll, (vote_party, yes)))
                .collect(),
        }
    }

    fn bill(version_id: i64) -> Bill {
        Bill {
            details: None,
            version_id,
            id: version_id.to_string(),
            title: String::new(),
            area: None,
            subjects: vec![],
            measure: String::new(),
            number: version_id as i32,
            year: 2023,
        }
    }

    #[test]
    fn ranks_shared_filtered_votes_across_parties() {
        let data = Data {
            extra: Default::default(),
            available: Default::default(),
            original: (4, 9),
            bills: (1..=4).map(bill).collect(),
            people: [
                (
                    "A",
                    person("Selected", "D", &[(1, true), (2, false), (3, false)]),
                ),
                ("B", person("Less overlap", "R", &[(2, false), (9, false)])),
                ("C", person("More overlap", "R", &[(1, true), (2, false)])),
                (
                    "D",
                    person("Disagreement", "R", &[(1, false), (2, false), (4, true)]),
                ),
                ("E", person("Same party", "D", &[(1, true)])),
                ("F", person("No overlap", "R", &[(4, true), (9, true)])),
                ("G", person("Independent", "I", &[(1, true)])),
                ("H", person("Another independent", "I", &[(1, false)])),
                ("J", person("Other affiliation", "U", &[(1, true)])),
            ]
            .into_iter()
            .map(|(id, person)| (id.into(), person))
            .collect(),
        };
        let result = compare(&data, "A").unwrap();
        assert_eq!(result.rolls, 4);
        assert_eq!(
            result
                .neighbors
                .iter()
                .map(|peer| (peer.id.as_str(), peer.agree, peer.shared))
                .collect::<Vec<_>>(),
            [
                ("C", 2, 2),
                ("G", 1, 1),
                ("B", 1, 1),
                ("J", 1, 1),
                ("D", 1, 2),
                ("H", 0, 1)
            ],
        );
        let independent = compare(&data, "G").unwrap();
        assert!(independent.neighbors.iter().any(|peer| peer.id == "J"));
        assert!(independent.neighbors.iter().any(|peer| peer.id == "A"));
        assert!(independent.neighbors.iter().all(|peer| peer.party != "I"));
        assert!(compare(&data, "unknown").is_none());
    }
}
