use super::{Data, fit, vote_columns};
use anyhow::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const FOLDS: usize = 5;
// Ridge penalty on the sum of squared errors, with unit-RMS PCA scores.
const RIDGE: f64 = 10.;
type Vote = (Option<bool>, bool);

/// Conditional prediction among the roll calls and members that pass the existing
/// eligibility filters. This estimates interpolation on an observed roll call,
/// since its calibration members' votes are known. It does not estimate
/// forecasting of future votes or independence from the eligibility filters.
pub(super) fn evaluate(data: &Data) -> Result<Value> {
    let columns = vote_columns(data);
    let people: Vec<_> = data.people.values().collect();
    if columns.len() < FOLDS || people.len() < FOLDS {
        return Ok(unavailable());
    }
    let bill_folds = folds(data.bills.iter().map(|bill| bill.id.as_str()));
    let member_folds = folds(data.people.keys().map(String::as_str));

    let mut totals = Loss::default();
    let mut bills = 0;
    let mut improved = 0;
    for fold in 0..FOLDS {
        let training = training_columns(&columns, &bill_folds, fold);
        let Ok(components) = fit(&training) else {
            return Ok(unavailable());
        };
        let scales = [0, 1].map(|axis| {
            let scores = &components[axis].scores;
            (scores.iter().map(|x| x * x).sum::<f64>() / scores.len() as f64).sqrt()
        });
        if scales.contains(&0.) {
            return Ok(unavailable());
        }
        let scores: Vec<_> = (0..people.len())
            .map(|member| [0, 1].map(|axis| components[axis].scores[member] / scales[axis]))
            .collect();
        for (bill, &assignment) in data.bills.iter().zip(&bill_folds) {
            if assignment != fold {
                continue;
            }
            let votes: Vec<_> = people
                .iter()
                .map(|p| p.choices.get(&bill.version_id).copied())
                .collect();
            let mut bill_loss = Loss::default();
            for held_out in 0..FOLDS {
                let Some(model) = calibrate(&votes, &scores, &member_folds, held_out) else {
                    return Ok(unavailable());
                };
                for (index, &member_fold) in member_folds.iter().enumerate() {
                    if member_fold == held_out
                        && let Some((party, yes)) = votes[index]
                    {
                        let (baseline, pca) = model.predict(party, scores[index]);
                        bill_loss.record(f64::from(yes), baseline, pca);
                    }
                }
            }
            if bill_loss.votes > 0 {
                bills += 1;
                improved += usize::from(bill_loss.pca + 1e-12 < bill_loss.baseline);
                totals.votes += bill_loss.votes;
                totals.pca += bill_loss.pca;
                totals.baseline += bill_loss.baseline;
            }
        }
    }
    if totals.votes == 0 {
        return Ok(unavailable());
    }
    Ok(json!({
        "votes": totals.votes,
        "bills": bills,
        "baseline_brier": totals.baseline / totals.votes as f64,
        "pca_brier": totals.pca / totals.votes as f64,
        "bills_improved_fraction": improved as f64 / bills as f64,
    }))
}

fn training_columns<'a>(
    columns: &'a [Vec<f64>],
    bill_folds: &[usize],
    held_out: usize,
) -> Vec<&'a [f64]> {
    columns
        .iter()
        .zip(bill_folds)
        .filter(|&(_, &assignment)| assignment != held_out)
        .map(|(column, _)| column.as_slice())
        .collect()
}

fn unavailable() -> Value {
    json!({"votes":0,"bills":0,"baseline_brier":null,"pca_brier":null,"bills_improved_fraction":null})
}

fn folds<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let mut order: Vec<_> = ids.enumerate().collect();
    order.sort_by_cached_key(|&(_, id)| (Sha256::digest(id.as_bytes()), id));
    let mut assignment = vec![0; order.len()];
    for (rank, (index, _)) in order.into_iter().enumerate() {
        assignment[index] = rank % FOLDS;
    }
    assignment
}

#[derive(Default)]
struct Loss {
    votes: usize,
    baseline: f64,
    pca: f64,
}

impl Loss {
    fn record(&mut self, observed: f64, baseline: f64, pca: f64) {
        self.votes += 1;
        self.baseline += (observed - baseline).powi(2);
        self.pca += (observed - pca).powi(2);
    }
}

#[derive(Clone, Copy, Default)]
struct Totals {
    count: usize,
    yes: f64,
    scores: [f64; 2],
}

impl Totals {
    fn add(&mut self, yes: f64, scores: [f64; 2]) {
        self.count += 1;
        self.yes += yes;
        for (total, score) in self.scores.iter_mut().zip(scores) {
            *total += score;
        }
    }

    fn means(self) -> (f64, [f64; 2]) {
        let n = self.count as f64;
        (self.yes / n, self.scores.map(|score| score / n))
    }
}

struct Model {
    rates: [f64; 3],
    means: [[f64; 2]; 3],
    slopes: [f64; 2],
}

impl Model {
    fn predict(&self, party: Option<bool>, scores: [f64; 2]) -> (f64, f64) {
        let group = party.map_or(2, usize::from);
        let p = self.rates[group];
        let [x, y] = scores;
        let [mx, my] = self.means[group];
        let fitted = p + self.slopes[0] * (x - mx) + self.slopes[1] * (y - my);
        (p, fitted.clamp(0., 1.))
    }
}

fn calibrate(
    votes: &[Option<Vote>],
    scores: &[[f64; 2]],
    member_folds: &[usize],
    held_out: usize,
) -> Option<Model> {
    let calibration = || {
        votes
            .iter()
            .zip(scores)
            .zip(member_folds)
            .filter(|&(_, &fold)| fold != held_out)
            .filter_map(|((&vote, &score), _)| {
                vote.map(|(party, yes)| (party, f64::from(yes), score))
            })
    };

    let mut totals = [Totals::default(); 3];
    for (party, yes, score) in calibration() {
        totals[2].add(yes, score);
        if let Some(party) = party {
            totals[usize::from(party)].add(yes, score);
        }
    }
    if totals[2].count == 0 {
        return None;
    }
    let [(p0, m0), (p1, m1), (p2, m2)] = totals.map(|group| {
        if group.count == 0 {
            totals[2].means()
        } else {
            group.means()
        }
    });
    let rates = [p0, p1, p2];
    let means = [m0, m1, m2];

    // Preserve each baseline at its calibration score mean. Fit common slopes
    // to the calibration residuals only. Other affiliations use chamber
    // means for the yes rate and the two scores.
    let [mut xx, mut xy, mut yy, mut xz, mut yz] = [RIDGE, 0., RIDGE, 0., 0.];
    for (party, yes, [x, y]) in calibration() {
        let group = party.map_or(2, usize::from);
        let x = x - means[group][0];
        let y = y - means[group][1];
        let z = yes - rates[group];
        xx += x * x;
        xy += x * y;
        yy += y * y;
        xz += x * z;
        yz += y * z;
    }
    let determinant = xx * yy - xy * xy;
    let slopes = [
        (yy * xz - xy * yz) / determinant,
        (xx * yz - xy * xz) / determinant,
    ];
    Some(Model {
        rates,
        means,
        slopes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_matrix_ignores_all_bills_in_the_target_fold() {
        let mut columns = vec![vec![1., 0.], vec![0., 1.], vec![0., 2.]];
        let assignments = [0, 1, 1];
        assert_eq!(training_columns(&columns, &assignments, 1), [&[1., 0.]]);
        columns[1][0] = 4.;
        columns[2][0] = 5.;
        assert_eq!(training_columns(&columns, &assignments, 1), [&[1., 0.]]);
    }

    #[test]
    fn calibration_ignores_all_votes_in_the_target_fold() {
        let mut votes = [
            Some((Some(false), false)),
            Some((Some(false), true)),
            Some((Some(true), false)),
            Some((None, true)),
        ];
        let scores = [[-2., -1.], [2., 1.], [10., 15.], [-10., -15.]];
        let assignments = [0, 1, 2, 2];
        let original = calibrate(&votes, &scores, &assignments, 2).unwrap();
        votes[2] = Some((Some(true), true));
        votes[3] = None;
        let changed = calibrate(&votes, &scores, &assignments, 2).unwrap();
        assert_eq!(original.rates, changed.rates);
        assert_eq!(original.means, changed.means);
        assert_eq!(original.slopes, changed.slopes);
        assert_eq!(original.predict(Some(true), scores[2]).0, 0.5);
        assert_eq!(original.predict(None, scores[3]).1, 0.);
    }

    #[test]
    fn folds_are_deterministic_and_balanced() {
        let ids = ["a", "b", "c", "d", "e", "f", "g"];
        let assignment = folds(ids.into_iter());
        let mut reversed = folds(ids.into_iter().rev());
        reversed.reverse();
        assert_eq!(assignment, reversed);
        assert!(
            (0..FOLDS).all(|fold| assignment.iter().filter(|&&item| item == fold).count() >= 1)
        );
    }
}
