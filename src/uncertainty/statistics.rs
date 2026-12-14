use anyhow::{Result, ensure};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Summary {
    pub n: usize,
    pub mean: Vec<f64>,
    pub sampling: Option<Sampling>,
}

#[derive(Serialize)]
pub(super) struct Sampling {
    sample_covariance: Vec<Vec<f64>>,
    mean_covariance: Vec<Vec<f64>>,
    standard_error: Vec<f64>,
    ci95: Vec<[f64; 2]>,
    zero_spread: Vec<bool>,
}

// Two-sided 95% Student critical values. For larger df use the expansion
// about the normal quantile through df^-3 (error below 2e-6 at df = 31).
fn critical(df: usize) -> f64 {
    const TABLE: [f64; 30] = [
        12.706205, 4.302653, 3.182446, 2.776445, 2.570582, 2.446912, 2.364624, 2.306004, 2.262157,
        2.228139, 2.200985, 2.178813, 2.160369, 2.144787, 2.131450, 2.119905, 2.109816, 2.100922,
        2.093024, 2.085963, 2.079614, 2.073873, 2.068658, 2.063899, 2.059539, 2.055529, 2.051831,
        2.048407, 2.045230, 2.042272,
    ];
    if df <= TABLE.len() {
        return TABLE[df - 1];
    }
    let z: f64 = 1.959963984540054;
    let v = df as f64;
    z + (z.powi(3) + z) / (4. * v)
        + (5. * z.powi(5) + 16. * z.powi(3) + 3. * z) / (96. * v.powi(2))
        + (3. * z.powi(7) + 19. * z.powi(5) + 17. * z.powi(3) - 15. * z) / (384. * v.powi(3))
}

pub(super) fn summarize(rows: &[Vec<f64>]) -> Result<Summary> {
    let n = rows.len();
    ensure!(n > 0, "empty seed ensemble");
    let origin = &rows[0];
    let d = origin.len();
    // Work relative to the first observation to retain small fluctuations
    // around large offsets and keep constant observables exactly constant.
    let mut offset = vec![0.; d];
    for row in rows {
        ensure!(row.len() == d, "inconsistent observable count");
        for i in 0..d {
            offset[i] += row[i] - origin[i];
        }
    }
    for x in &mut offset {
        *x /= n as f64;
    }
    let mean: Vec<_> = (0..d).map(|i| origin[i] + offset[i]).collect();
    ensure!(
        mean.iter().all(|v| v.is_finite()),
        "non-finite ensemble mean"
    );
    if n == 1 {
        return Ok(Summary {
            n,
            mean,
            sampling: None,
        });
    }
    let mut sample_covariance = vec![vec![0.; d]; d];
    for i in 0..d {
        for j in 0..=i {
            let s = rows
                .iter()
                .map(|row| (row[i] - origin[i] - offset[i]) * (row[j] - origin[j] - offset[j]))
                .sum::<f64>()
                / (n - 1) as f64;
            ensure!(s.is_finite(), "non-finite sample covariance");
            sample_covariance[i][j] = s;
            sample_covariance[j][i] = s;
        }
    }
    let mean_covariance: Vec<Vec<_>> = sample_covariance
        .iter()
        .map(|row| row.iter().map(|v| v / n as f64).collect())
        .collect();
    let standard_error: Vec<_> = (0..d).map(|i| mean_covariance[i][i].sqrt()).collect();
    let t = critical(n - 1);
    let ci95: Vec<_> = mean
        .iter()
        .zip(&standard_error)
        .map(|(m, se)| [m - t * se, m + t * se])
        .collect();
    ensure!(
        ci95.iter().flatten().all(|x| x.is_finite()),
        "non-finite interval"
    );
    let zero_spread = standard_error.iter().map(|&v| v == 0.).collect();
    Ok(Summary {
        n,
        mean,
        sampling: Some(Sampling {
            sample_covariance,
            mean_covariance,
            standard_error,
            ci95,
            zero_spread,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anticorrelated_samples_and_student_interval() -> Result<()> {
        let s = summarize(&[vec![1., 6.], vec![2., 4.], vec![3., 2.]])?;
        assert_eq!(s.mean, [2., 4.]);
        let a = s.sampling.unwrap();
        assert_eq!(a.sample_covariance, [[1., -2.], [-2., 4.]]);
        assert_eq!(a.mean_covariance[0][1], -2. / 3.);
        assert!((a.ci95[0][1] - 4.48414).abs() < 1e-5);
        assert!((critical(31) - 2.039513446).abs() < 1e-5);
        Ok(())
    }

    #[test]
    fn single_seed_is_distinct_from_no_observed_spread() -> Result<()> {
        assert!(summarize(&[vec![1.]])?.sampling.is_none());
        let s = summarize(&[vec![0.1], vec![0.1], vec![0.1]])?
            .sampling
            .unwrap();
        assert_eq!(s.zero_spread, [true]);
        assert_eq!(s.ci95, [[0.1, 0.1]]);
        assert!(summarize(&[vec![f64::NAN]]).is_err());
        assert!(summarize(&[vec![0.], vec![1e300]]).is_err());
        Ok(())
    }
}
