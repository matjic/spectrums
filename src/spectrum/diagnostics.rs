use super::{Bill, Component, dot, fit_n, norm, subtract};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn diagnostics(
    bills: &[Bill],
    columns: &[Vec<f64>],
    parties: &[Option<bool>],
    ordinary: &std::collections::HashSet<i64>,
) -> Result<Value> {
    ensure!(
        bills.len() == columns.len(),
        "each bill needs one vote column"
    );
    ensure!(
        columns.iter().all(|column| column.len() == parties.len()),
        "each member needs a party entry"
    );
    let refs: Vec<_> = columns.iter().map(Vec::as_slice).collect();
    let components = fit_n(&refs, 3)?;
    let suspension_share: Vec<f64> = components
        .iter()
        .map(|c| {
            bills
                .iter()
                .zip(&c.weights)
                .filter(|(b, _)| !ordinary.contains(&b.version_id))
                .map(|(_, w)| w * w)
                .sum()
        })
        .collect();
    let variance: Vec<_> = components
        .iter()
        .map(|component| component.variance)
        .collect();
    let party_r2: Vec<_> = components
        .iter()
        .map(|component| explained_by_party(&component.scores, parties))
        .collect();
    let strongest: Vec<Vec<_>> = components
        .iter()
        .map(|component| {
            let mut ranked: Vec<_> = bills.iter().zip(&component.weights).collect();
            ranked.sort_by(|(bill_a, a), (bill_b, b)| {
                b.abs()
                    .total_cmp(&a.abs())
                    .then_with(|| bill_a.id.cmp(&bill_b.id))
            });
            ranked
                .into_iter()
                .take(3)
                .map(|(bill, _)| &bill.id)
                .collect()
        })
        .collect();

    let mut stability = [vec![], vec![], vec![]];
    let mut subspace = Vec::new();
    for round in 0..7 {
        // Match the existing split diagnostic's deterministic bill assignment.
        let mut order: Vec<_> = (0..bills.len()).collect();
        order.sort_by_cached_key(|&i| Sha256::digest(format!("{round}:{}", bills[i].id)));
        let halves: [Vec<_>; 2] = [0, 1].map(|half| {
            order
                .iter()
                .skip(half)
                .step_by(2)
                .map(|&i| refs[i])
                .collect()
        });
        if let (Ok(a), Ok(b)) = (fit_n(&halves[0], 3), fit_n(&halves[1], 3))
            && let (Ok(a), Ok(b)) = (unit_scores(&a), unit_scores(&b))
        {
            for i in 0..3 {
                stability[i].push(dot(&a[i], &b[i]).abs().min(1.));
            }
            if let (Ok(a), Ok(b)) = (plane_basis(&a), plane_basis(&b)) {
                subspace.push(plane_similarity(&a, &b));
            }
        }
    }
    let splits = subspace.len();
    Ok(json!({
        "variance": variance,
        "suspension_share":suspension_share,
        "party_r2": party_r2,
        "stability": stability.map(median),
        "subspace": median(subspace),
        "splits": splits,
        "bills": strongest,
    }))
}

fn explained_by_party(scores: &[f64], parties: &[Option<bool>]) -> Option<f64> {
    let labeled = || {
        scores
            .iter()
            .copied()
            .zip(parties.iter().copied())
            .filter_map(|(score, party)| party.map(|party| (score, usize::from(party))))
    };
    let mut counts = [0.; 2];
    let mut sums = [0.; 2];
    for (score, party) in labeled() {
        counts[party] += 1.;
        sums[party] += score;
    }
    if counts.contains(&0.) {
        return None;
    }
    let mean = (sums[0] + sums[1]) / (counts[0] + counts[1]);
    let party_means = [sums[0] / counts[0], sums[1] / counts[1]];
    let between: f64 = (0..2)
        .map(|i| counts[i] * (party_means[i] - mean).powi(2))
        .sum();
    let total: f64 = labeled().map(|(score, _)| (score - mean).powi(2)).sum();
    (total > 0.).then(|| (between / total).min(1.))
}

fn unit_scores(components: &[Component]) -> Result<[Vec<f64>; 3]> {
    let mut scores = [0, 1, 2].map(|i| {
        let scores = &components[i].scores;
        let mean = scores.iter().sum::<f64>() / scores.len() as f64;
        scores.iter().map(|score| score - mean).collect::<Vec<_>>()
    });
    for axis in &mut scores {
        norm(axis)?;
    }
    Ok(scores)
}

fn plane_basis(scores: &[Vec<f64>; 3]) -> Result<[Vec<f64>; 2]> {
    let mut second = scores[2].clone();
    subtract(&mut second, &scores[1], dot(&scores[1], &scores[2]));
    norm(&mut second)?;
    Ok([scores[1].clone(), second])
}

fn plane_similarity(left: &[Vec<f64>; 2], right: &[Vec<f64>; 2]) -> f64 {
    // Half the squared Frobenius norm of the cross-Gram matrix. This is
    // the mean squared cosine of the two principal angles between the planes.
    let squared = left
        .iter()
        .flat_map(|a| right.iter().map(move |b| dot(a, b).powi(2)));
    (squared.sum::<f64>() / 2.).min(1.)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some((values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_similarity_ignores_axis_rotation_and_swap() {
        let left = [vec![1., 0., 0.], vec![0., 1., 0.]];
        let swapped = [vec![0., -1., 0.], vec![1., 0., 0.]];
        let rotated = [vec![0.6, 0.8, 0.], vec![-0.8, 0.6, 0.]];
        let partial = [vec![1., 0., 0.], vec![0., 0., 1.]];
        assert_eq!(plane_similarity(&left, &swapped), 1.);
        assert_eq!(plane_similarity(&left, &rotated), 1.);
        assert_eq!(plane_similarity(&left, &partial), 0.5);
    }

    #[test]
    fn median_handles_odd_even_and_missing_splits() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![1., 0.]), Some(0.5));
        assert_eq!(median(vec![1., 0., 0.25]), Some(0.25));
    }

    #[test]
    fn party_r2_recenters_and_omits_unlabeled_scores() {
        let parties = [Some(false), Some(true), Some(true), None];
        assert_eq!(explained_by_party(&[2., 4., 4., 1000.], &parties), Some(1.));
        assert_eq!(explained_by_party(&[4., 3., 5., 1000.], &parties), Some(0.));
        assert_eq!(explained_by_party(&[4., 4., 4., 1000.], &parties), None);
        assert_eq!(explained_by_party(&[4., 5.], &[Some(false), None]), None);
    }
}
