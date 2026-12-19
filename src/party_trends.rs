use crate::spectrum::Data;
use serde_json::{Value, json};

pub(crate) fn metrics(data: &Data) -> Value {
    let mut casts = 0;
    let (mut within, mut between) = (0., 0.);
    let (mut gap, mut gap_bills) = (0., 0);
    let mut majority_votes = [0; 2];
    let mut cohesion_casts = [0; 2];

    for bill in &data.bills {
        let mut yes = [0; 2];
        let mut no = [0; 2];
        for member in data.people.values() {
            if let Some(&(Some(republican), voted_yes)) = member.choices.get(&bill.version_id) {
                let party = usize::from(republican);
                if voted_yes {
                    yes[party] += 1;
                } else {
                    no[party] += 1;
                }
            }
        }
        let counts = [yes[0] + no[0], yes[1] + no[1]];
        let roll_casts = counts[0] + counts[1];
        if roll_casts == 0 {
            continue;
        }

        // Center each vote at the roll's pooled D/R mean. Decompose the
        // resulting sum of squares by party, then pool over observed casts.
        let roll_mean = (yes[0] + yes[1]) as f64 / roll_casts as f64;
        let mut rates = [0.; 2];
        casts += roll_casts;
        for party in 0..2 {
            let count = counts[party];
            if count == 0 {
                continue;
            }
            let rate = yes[party] as f64 / count as f64;
            rates[party] = rate;
            within += count as f64 * rate * (1. - rate);
            between += count as f64 * (rate - roll_mean).powi(2);
            // Cohesion counts each observed cast on rolls with a strict
            // majority in its own party. Tied party votes have no majority.
            if yes[party] != no[party] {
                majority_votes[party] += yes[party].max(no[party]);
                cohesion_casts[party] += count;
            }
        }
        // The yes-rate gap weights each bill with both parties equally.
        if counts[0] > 0 && counts[1] > 0 {
            gap += (rates[0] - rates[1]).abs();
            gap_bills += 1;
        }
    }

    let total = within + between;
    let per_cast = |sum: f64| (casts > 0).then(|| sum / casts as f64);
    let cohesion = |party: usize| {
        (cohesion_casts[party] > 0)
            .then(|| majority_votes[party] as f64 / cohesion_casts[party] as f64)
    };
    json!({
        "between_share": (total > 0.).then(|| between / total),
        "within": per_cast(within),
        "between": per_cast(between),
        "total": per_cast(total),
        "d_cohesion": cohesion(0),
        "r_cohesion": cohesion(1),
        "gap": (gap_bills > 0).then(|| gap / gap_bills as f64),
        "casts": casts,
        "d_cohesion_casts": cohesion_casts[0],
        "r_cohesion_casts": cohesion_casts[1],
        "gap_bills": gap_bills,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Bill, Person};

    fn data() -> Data {
        let bills = (1..=3)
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
            (
                "a",
                vec![(1, (Some(false), true)), (2, (Some(true), false))],
            ),
            (
                "b",
                vec![(1, (Some(false), true)), (2, (Some(false), true))],
            ),
            (
                "c",
                vec![(1, (Some(true), false)), (2, (Some(false), false))],
            ),
            ("d", vec![(1, (Some(true), false)), (2, (None, true))]),
            ("e", vec![(3, (Some(false), true))]),
        ]
        .into_iter()
        .map(|(id, choices)| {
            (
                id.into(),
                Person {
                    name: id.into(),
                    party: "I".into(),
                    state: String::new(),
                    choices: choices.into_iter().collect(),
                },
            )
        })
        .collect();
        Data {
            bills,
            people,
            extra: Default::default(),
            available: Default::default(),
            original: (3, 5),
        }
    }

    #[test]
    fn decomposes_roll_variance_and_uses_per_roll_affiliation() {
        let result = metrics(&data());
        for (key, expected) in [
            ("within", 1. / 16.),
            ("between", 7. / 48.),
            ("total", 5. / 24.),
            ("between_share", 0.7),
            ("gap", 0.75),
            ("d_cohesion", 1.),
            ("r_cohesion", 1.),
        ] {
            assert!(
                (result[key].as_f64().unwrap() - expected).abs() < 1e-12,
                "{key}"
            );
        }
        assert_eq!(result["casts"], 8);
        assert_eq!(result["gap_bills"], 2);
        assert_eq!(result["d_cohesion_casts"], 3);
        assert_eq!(result["r_cohesion_casts"], 3);
    }

    #[test]
    fn undefined_rates_are_null() {
        let mut data = data();
        data.people.clear();
        let result = metrics(&data);
        for key in [
            "within",
            "between",
            "total",
            "between_share",
            "gap",
            "d_cohesion",
            "r_cohesion",
        ] {
            assert!(result[key].is_null(), "{key}");
        }
    }
}
