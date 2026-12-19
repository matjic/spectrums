use crate::spectrum::{Data, vote_columns};
use serde_json::{Value, json};

#[derive(Default, Clone, Copy)]
pub(crate) struct Comparison {
    pub opposed: usize,
    pub shared: usize,
    pub party_opposed: usize,
    pub party_shared: usize,
}

pub(crate) fn comparisons(data: &Data) -> Vec<Comparison> {
    let fitted = data.people.len();
    let mut rows = vec![Comparison::default(); fitted + data.extra.len()];
    for bill in &data.bills {
        let choices: Vec<_> = data
            .people
            .values()
            .chain(data.extra.values())
            .map(|p| p.choices.get(&bill.version_id).copied())
            .collect();
        let mut margin = 0i32;
        let mut party_margin = [0i32; 2];
        for &(party, yes) in choices[..fitted].iter().flatten() {
            let vote = if yes { 1 } else { -1 };
            margin += vote;
            if let Some(p) = party {
                party_margin[usize::from(p)] += vote;
            }
        }
        for (index, (row, choice)) in rows.iter_mut().zip(choices).enumerate() {
            let Some((party, yes)) = choice else { continue };
            let vote = if yes { 1 } else { -1 };
            let fitted_vote = if index < fitted { vote } else { 0 };
            let others = margin - fitted_vote;
            if others != 0 {
                row.shared += 1;
                row.opposed += usize::from((others > 0) != yes);
            }
            // A missing party bloc (including independent) is not a party majority.
            if let Some(p) = party {
                let peers = party_margin[usize::from(p)] - fitted_vote;
                if peers != 0 {
                    row.party_shared += 1;
                    row.party_opposed += usize::from((peers > 0) != yes);
                }
            }
        }
    }
    rows
}

pub(crate) fn metrics(data: &Data) -> Value {
    let columns = vote_columns(data);
    let members: Vec<_> = data
        .people
        .iter()
        .chain(&data.extra)
        .zip(comparisons(data))
        .map(|((id, m), c)| {
            json!({
                "id":id,"name":m.name,"party":m.party,"opposed":c.opposed,"shared":c.shared,
                "party_opposed":c.party_opposed,"party_shared":c.party_shared
            })
        })
        .collect();
    json!({"rolls":data.bills.len(),"dimensions":effective_dimensions(&columns),
        "fitted":data.people.len(),"members":members})
}

fn dot(left: &[f64], right: &[f64]) -> f64 {
    left.iter().zip(right).map(|(x, y)| x * y).sum()
}

fn effective_dimensions(columns: &[Vec<f64>]) -> Option<f64> {
    // Scaling the Gram matrix to a covariance matrix cancels in this ratio.
    // X'X and XX' share the same non-zero eigenvalues. For large vote
    // selections, compute the smaller member-by-member matrix instead.
    if let Some(first) = columns.first()
        && columns.len() > first.len()
        && !first.is_empty()
    {
        let mut members = vec![vec![0.; columns.len()]; first.len()];
        for (j, column) in columns.iter().enumerate() {
            for (member, &value) in members.iter_mut().zip(column) {
                member[j] = value;
            }
        }
        return effective_dimensions(&members);
    }
    let mut trace = 0.;
    let mut squared_trace = 0.;
    for (index, column) in columns.iter().enumerate() {
        let diagonal = dot(column, column);
        trace += diagonal;
        squared_trace += diagonal * diagonal;
        for earlier in &columns[..index] {
            let entry = dot(column, earlier);
            squared_trace += 2. * entry * entry;
        }
    }
    (squared_trace > 0.).then(|| trace * trace / squared_trace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Bill, Person};

    #[test]
    fn effective_rank_of_identical_and_orthogonal_columns() {
        assert_eq!(effective_dimensions(&[vec![0., 0.]]), None);
        assert_eq!(
            effective_dimensions(&[vec![1., -1.], vec![1., -1.]]),
            Some(1.)
        );
        assert_eq!(
            effective_dimensions(&[vec![1., -1.], vec![1., 1.]]),
            Some(2.)
        );
    }

    #[test]
    fn more_votes_than_members_uses_the_same_effective_rank() {
        let votes = [vec![1., 0.], vec![0., 1.], vec![1., 0.]];
        assert_eq!(effective_dimensions(&votes), Some(1.8));
        assert_eq!(effective_dimensions(&[]), None);
    }

    #[test]
    fn comparisons_exclude_self_peer_ties_and_missing_votes() {
        let bills = (1..=2)
            .map(|version_id| Bill {
                details: None,
                id: version_id.to_string(),
                version_id,
                title: String::new(),
                area: None,
                subjects: vec![],
                measure: String::new(),
                number: version_id as i32,
                year: 2023,
            })
            .collect();
        let people = [
            ("a", vec![(1, (false, true)), (2, (true, true))]),
            ("b", vec![(1, (false, true)), (2, (true, true))]),
            ("c", vec![(1, (false, false)), (2, (false, false))]),
            ("d", vec![]),
        ]
        .into_iter()
        .map(|(id, choices)| {
            (
                id.into(),
                Person {
                    name: id.into(),
                    party: "D".into(),
                    state: String::new(),
                    choices: choices
                        .into_iter()
                        .map(|(k, (p, y))| (k, (Some(p), y)))
                        .collect(),
                },
            )
        })
        .collect();
        let value = metrics(&Data {
            bills,
            people,
            extra: Default::default(),
            available: Default::default(),
            original: (0, 0),
        });
        assert_eq!(value["rolls"], 2);
        assert_eq!(value["dimensions"], 1.);
        let members = value["members"].as_array().unwrap();
        assert_eq!(members[2]["opposed"], 2);
        assert_eq!(members[2]["shared"], 2);
        assert_eq!(members[0]["shared"], 0);
        let comparisons: Vec<_> = members
            .iter()
            .map(|member| {
                (
                    member["party_opposed"].as_u64(),
                    member["party_shared"].as_u64(),
                )
            })
            .collect();
        assert_eq!(
            comparisons,
            [
                (Some(0), Some(1)),
                (Some(0), Some(1)),
                (Some(1), Some(1)),
                (Some(0), Some(0)),
            ]
        );
    }

    #[test]
    fn projected_members_compare_with_all_fitted_votes() {
        let bill = Bill {
            details: None,
            id: "1".into(),
            version_id: 1,
            title: String::new(),
            area: None,
            subjects: vec![],
            measure: String::new(),
            number: 1,
            year: 2023,
        };
        let person = |name: &str, vote: Option<bool>| Person {
            name: name.into(),
            party: "D".into(),
            state: String::new(),
            choices: vote
                .into_iter()
                .map(|yes| (1, (Some(false), yes)))
                .collect(),
        };
        let result = metrics(&Data {
            bills: vec![bill],
            people: [("fitted".into(), person("Fitted", Some(true)))].into(),
            extra: [
                ("projected".into(), person("Projected", Some(false))),
                ("no_votes".into(), person("No votes", None)),
            ]
            .into(),
            available: Default::default(),
            original: (1, 3),
        });
        assert_eq!(result["fitted"], 1);
        let members = result["members"].as_array().unwrap();
        assert_eq!(members[0]["id"], "fitted");
        assert_eq!(members[0]["shared"], 0);
        assert_eq!(members[0]["party_shared"], 0);
        assert_eq!(members[1]["id"], "no_votes");
        assert_eq!(members[1]["shared"], 0);
        assert_eq!(members[2]["id"], "projected");
        assert_eq!(members[2]["opposed"], 1);
        assert_eq!(members[2]["shared"], 1);
        assert_eq!(members[2]["party_opposed"], 1);
        assert_eq!(members[2]["party_shared"], 1);
    }
}
