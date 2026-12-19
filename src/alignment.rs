// Align current scores to reference scores through the origin.
pub(crate) fn align(pairs: &[([f64; 2], [f64; 2])], rotate: bool) -> Option<([[f64; 2]; 2], f64)> {
    let mut current_scale = 0.0_f64;
    let mut reference_scale = 0.0_f64;
    for (current, reference) in pairs {
        for (&x, &y) in current.iter().zip(reference) {
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            current_scale = current_scale.max(x.abs());
            reference_scale = reference_scale.max(y.abs());
        }
    }
    if current_scale == 0. || reference_scale == 0. {
        return None;
    }

    // The normalization is only for numerical stability. The returned matrix
    // contains no scaling.
    let mut cross = [[0.; 2]; 2];
    let mut current_energy = 0.;
    let mut reference_energy = 0.;
    for (current, reference) in pairs {
        let [x, y] = current.map(|v| v / current_scale);
        let [u, v] = reference.map(|v| v / reference_scale);
        current_energy += x * x + y * y;
        reference_energy += u * u + v * v;
        cross[0][0] += u * x;
        cross[0][1] += u * y;
        cross[1][0] += v * x;
        cross[1][1] += v * y;
    }
    let [[xx, xy], [yx, yy]] = cross;
    let (matrix, dot) = if rotate {
        // In 2D, each orthogonal matrix is either a rotation or a reflection.
        // For each family the best angle follows directly from the cross terms.
        let (rc, rs) = (xx + yy, yx - xy);
        let (fc, fs) = (xx - yy, xy + yx);
        let rotation = rc.hypot(rs);
        let reflection = fc.hypot(fs);
        if rotation == 0. && reflection == 0. {
            return None;
        }
        if rotation >= reflection {
            let (c, s) = (rc / rotation, rs / rotation);
            ([[c, -s], [s, c]], rotation)
        } else {
            let (c, s) = (fc / reflection, fs / reflection);
            ([[c, s], [s, -c]], reflection)
        }
    } else {
        let signs = [xx, yy].map(|v| if v < 0. { -1. } else { 1. });
        ([[signs[0], 0.], [0., signs[1]]], xx.abs() + yy.abs())
    };
    (dot > 0.).then(|| {
        let fit = dot / current_energy.sqrt() / reference_energy.sqrt();
        (matrix, fit.min(1.))
    })
}

#[cfg(test)]
mod tests {
    use super::align;

    #[test]
    fn recovers_rotation_and_reflection() {
        let (c, s) = (0.6, 0.8);
        for expected in [[[c, -s], [s, c]], [[c, s], [s, -c]]] {
            let pairs = [[1., 3.], [-2., 5.], [3., 0.]].map(|[x, y]| {
                let [[a, b], [c, d]] = expected;
                ([x, y], [a * x + b * y, c * x + d * y])
            });
            let (matrix, fit) = align(&pairs, true).unwrap();
            assert!((fit - 1.).abs() < 1e-12);
            for (row, expected_row) in matrix.iter().zip(expected) {
                for (element, expected_element) in row.iter().zip(expected_row) {
                    assert!((element - expected_element).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn sign_alignment_is_deterministic_and_preserves_axis_order() {
        let (matrix, fit) = align(&[([2., 1.], [-2., 0.])], false).unwrap();
        assert_eq!(matrix, [[-1., 0.], [0., 1.]]);
        assert!((fit - 2. / 5.0_f64.sqrt()).abs() < 1e-12);
        assert!(align(&[([1., 0.], [0., 1.])], false).is_none());
        assert_eq!(
            align(&[([1., 0.], [0., 1.])], true).unwrap(),
            ([[0., -1.], [1., 0.]], 1.)
        );
    }

    #[test]
    fn rejects_missing_nonfinite_or_uncorrelated_overlap() {
        assert!(align(&[], true).is_none());
        assert!(align(&[([1., 0.], [0., 0.])], false).is_none());
        assert!(align(&[([1., f64::NAN], [1., 1.])], true).is_none());
        assert!(align(&[([1., 0.], [1., 1.]), ([-1., 0.], [1., 1.])], true).is_none());
    }
}
