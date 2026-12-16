use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub min: f64,
    pub avg: f64,
    pub max: f64,
    pub p95: f64,
}

impl Stats {
    pub fn from_samples(samples: &[f64]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }

        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);

        let sum: f64 = sorted.iter().sum();
        let avg = sum / sorted.len() as f64;
        let p95_index = ((sorted.len() as f64 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);

        Some(Self {
            min: round3(sorted[0]),
            avg: round3(avg),
            max: round3(sorted[sorted.len() - 1]),
            p95: round3(sorted[p95_index]),
        })
    }
}

pub(crate) fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_stats() {
        let stats = Stats::from_samples(&[10.0, 20.0, 30.0]).unwrap();
        assert_eq!(stats.min, 10.0);
        assert_eq!(stats.avg, 20.0);
        assert_eq!(stats.max, 30.0);
        assert_eq!(stats.p95, 30.0);
    }

    #[test]
    fn handles_single_sample() {
        let stats = Stats::from_samples(&[7.5]).unwrap();
        assert_eq!(stats.min, 7.5);
        assert_eq!(stats.avg, 7.5);
        assert_eq!(stats.max, 7.5);
        assert_eq!(stats.p95, 7.5);
    }

    #[test]
    fn returns_none_for_empty_samples() {
        assert!(Stats::from_samples(&[]).is_none());
    }
}
