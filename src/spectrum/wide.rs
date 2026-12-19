use super::{Component, dot, norm, subtract};
use anyhow::{Result, ensure};

/// Apply X'X as X'(Xv), avoiding a quadratic allocation and computing
/// pairwise vote-column products only through the current iterate.
pub(super) fn fit(columns: &[&[f64]], count: usize) -> Result<Vec<Component>> {
    ensure!(columns.len() >= count, "not enough columns");
    if count == 0 {
        return Ok(vec![]);
    }
    let members = columns[0].len();
    ensure!(
        columns.iter().all(|column| column.len() == members),
        "vote columns must have the same length"
    );
    let trace: f64 = columns.iter().map(|column| dot(column, column)).sum();
    ensure!(
        trace.is_finite() && trace > 0.,
        "insufficient independent variation"
    );

    let mut components: Vec<Component> = Vec::with_capacity(count);
    let mut projected = vec![0.; members];
    let mut next = vec![0.; columns.len()];
    for k in 0..count {
        // The seed, convergence threshold, and sign rule match the Gram fit.
        let mut weights: Vec<_> = (0..columns.len())
            .map(|i| ((1 + i * 17 + k * 31) as f64).sin())
            .collect();
        norm(&mut weights)?;
        let mut converged = false;
        for _ in 0..1500 {
            project(columns, &weights, &mut projected);
            for (column, weight) in columns.iter().zip(&mut next) {
                *weight = dot(column, &projected);
            }
            for component in &components {
                let overlap = dot(&next, &component.weights);
                subtract(&mut next, &component.weights, overlap);
            }
            norm(&mut next)?;
            let alignment = dot(&next, &weights).abs();
            std::mem::swap(&mut next, &mut weights);
            if alignment > 1. - 1e-12 {
                converged = true;
                break;
            }
        }
        ensure!(converged, "PCA failed to converge");
        if *weights
            .iter()
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap()
            < 0.
        {
            for weight in &mut weights {
                *weight = -*weight;
            }
        }
        project(columns, &weights, &mut projected);
        let variance = dot(&projected, &projected) / trace;
        components.push(Component {
            weights,
            scores: projected.clone(),
            variance,
        });
    }
    Ok(components)
}

fn project(columns: &[&[f64]], weights: &[f64], projected: &mut [f64]) {
    projected.fill(0.);
    for (column, &weight) in columns.iter().zip(weights) {
        subtract(projected, column, -weight);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_fit_recovers_known_axes_and_variance() {
        let basis: [&[f64]; 3] = [&[3., -3., 0., 0.], &[1., 1., -1., -1.], &[0., 0., 1., -1.]];
        let columns: Vec<_> = basis.into_iter().cycle().take(360).collect();
        let fitted = fit(&columns, 3).unwrap();
        for (i, (&variance, component)) in [0.75, 1. / 6., 1. / 12.].iter().zip(&fitted).enumerate()
        {
            assert!((component.variance - variance).abs() < 1e-9);
            assert!((dot(&component.weights, &component.weights) - 1.).abs() < 1e-12);
            let expected = basis[i];
            let alignment = dot(&component.scores, expected)
                / (dot(&component.scores, &component.scores) * dot(expected, expected)).sqrt();
            assert!(alignment.abs() > 1. - 1e-9);
            let largest = component
                .weights
                .iter()
                .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap();
            assert!(*largest > 0.);
            for earlier in &fitted[..i] {
                assert!(dot(&component.weights, &earlier.weights).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn wide_fit_rejects_rank_deficiency_and_mismatched_lengths() {
        let repeated: [&[f64]; 360] = [&[1., -1.]; 360];
        assert!(fit(&repeated, 2).is_err());
        assert!(fit(&[&[1., -1.], &[1.]], 1).is_err());
    }
}
