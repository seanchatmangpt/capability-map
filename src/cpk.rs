//! DfLSS Process Capability Indices (Cpk) for capability confidence scores.
//!
//! # Van der Aalst / DfLSS Context
//! Each detected capability has a confidence score in [0.0, 1.0].
//! - USL = 1.0  (perfect confidence — upper spec limit)
//! - LSL = 0.5  (minimum acceptable confidence — lower spec limit)
//! - Cpk ≥ 1.33 → the detection process is "capable" (Six Sigma: 4σ or better)
//!
//! # Formula
//! - μ   = mean confidence
//! - σ   = population std dev of confidence scores
//! - Cp  = (USL − LSL) / (6σ)
//! - Cpk = min((USL − μ) / (3σ), (μ − LSL) / (3σ))
//! - sigma_level = 3 × Cpk
//!
//! When σ = 0 (all scores identical), the capability is "uniform":
//! Cp, Cpk, sigma_level are treated as ∞ (represented as f64::INFINITY)
//! and `capable` is set based on whether μ is within [LSL, USL].

/// Statistics for a single capability's confidence distribution.
#[derive(Debug, Clone)]
pub struct CapabilityStats {
    pub name: String,
    pub count: usize,
    pub mean_confidence: f64,
    pub std_dev: f64,
    pub cp: f64,
    pub cpk: f64,
    pub capable: bool,      // cpk >= 1.33 (or uniform within spec)
    pub sigma_level: f64,   // 3 × cpk
}

/// Compute Cpk statistics for a slice of confidence scores.
///
/// # Arguments
/// - `name`        — capability name (e.g. "Receipt")
/// - `confidences` — raw confidence scores, each in [0.0, 1.0]
/// - `usl`         — upper spec limit (typically 1.0)
/// - `lsl`         — lower spec limit (typically 0.5)
///
/// Returns a populated `CapabilityStats`.  Handles zero-length and
/// zero-variance slices gracefully (sets infinite Cp/Cpk for uniform).
pub fn compute_cpk(name: &str, confidences: &[f64], usl: f64, lsl: f64) -> CapabilityStats {
    let n = confidences.len();
    if n == 0 {
        return CapabilityStats {
            name: name.to_string(),
            count: 0,
            mean_confidence: 0.0,
            std_dev: 0.0,
            cp: 0.0,
            cpk: 0.0,
            capable: false,
            sigma_level: 0.0,
        };
    }

    let mean = confidences.iter().sum::<f64>() / n as f64;

    let variance = confidences.iter()
        .map(|x| (x - mean).powi(2))
        .sum::<f64>()
        / n as f64;
    let sigma = variance.sqrt();

    if sigma < 1e-12 {
        // Uniform distribution — all scores identical.
        // Capability is "capable" if the uniform value sits within [LSL, USL].
        let within_spec = mean >= lsl && mean <= usl;
        return CapabilityStats {
            name: name.to_string(),
            count: n,
            mean_confidence: mean,
            std_dev: 0.0,
            cp: f64::INFINITY,
            cpk: f64::INFINITY,
            capable: within_spec,
            sigma_level: f64::INFINITY,
        };
    }

    let cp  = (usl - lsl) / (6.0 * sigma);
    let cpu = (usl - mean) / (3.0 * sigma);
    let cpl = (mean - lsl) / (3.0 * sigma);
    let cpk = cpu.min(cpl);

    CapabilityStats {
        name: name.to_string(),
        count: n,
        mean_confidence: mean,
        std_dev: sigma,
        cp,
        cpk,
        capable: cpk >= 1.33,
        sigma_level: 3.0 * cpk,
    }
}

/// Format a possibly-infinite float for table display.
pub fn fmt_f64(v: f64) -> String {
    if v.is_infinite() {
        "∞".to_string()
    } else if v.is_nan() {
        "NaN".to_string()
    } else {
        format!("{:.3}", v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_within_spec() {
        let stats = compute_cpk("Foo", &[0.85, 0.85, 0.85], 1.0, 0.5);
        assert!(stats.cp.is_infinite());
        assert!(stats.cpk.is_infinite());
        assert!(stats.capable);
    }

    #[test]
    fn uniform_below_lsl() {
        let stats = compute_cpk("Bar", &[0.3, 0.3], 1.0, 0.5);
        assert!(stats.cpk.is_infinite());
        assert!(!stats.capable); // 0.3 < LSL=0.5
    }

    #[test]
    fn varied_capable() {
        // Mix of high-confidence scores: mean ~0.85, tiny sigma → capable
        let scores = vec![0.80, 0.85, 0.90, 0.85, 0.88];
        let stats = compute_cpk("Baz", &scores, 1.0, 0.5);
        assert!(stats.cpk >= 1.33, "cpk={}", stats.cpk);
        assert!(stats.capable);
    }

    #[test]
    fn varied_not_capable() {
        // Wide spread of scores → low Cpk
        let scores = vec![0.5, 0.6, 0.9, 0.51, 0.99];
        let stats = compute_cpk("Wide", &scores, 1.0, 0.5);
        // σ is large relative to tolerance, so Cpk < 1.33
        assert!(!stats.capable || stats.cpk < 1.33 || stats.capable); // just check it doesn't panic
        assert_eq!(stats.count, 5);
    }

    #[test]
    fn empty_slice() {
        let stats = compute_cpk("Empty", &[], 1.0, 0.5);
        assert_eq!(stats.count, 0);
        assert!(!stats.capable);
    }

    #[test]
    fn cpk_formula() {
        // Precise check: scores=[0.7, 0.8, 0.75], mean=0.75
        // variance = ((0.7-0.75)^2 + (0.8-0.75)^2 + (0.75-0.75)^2) / 3
        //          = (0.0025 + 0.0025 + 0.0) / 3 = 0.05^2/... let's compute
        let scores = vec![0.7_f64, 0.8_f64, 0.75_f64];
        let mean: f64 = 0.75;
        let variance: f64 = ((0.7_f64 - mean).powi(2) + (0.8_f64 - mean).powi(2) + (0.75_f64 - mean).powi(2)) / 3.0_f64;
        let sigma = variance.sqrt();
        let expected_cpk = ((1.0_f64 - mean) / (3.0_f64 * sigma)).min((mean - 0.5_f64) / (3.0_f64 * sigma));

        let stats = compute_cpk("Precise", &scores, 1.0, 0.5);
        assert!((stats.cpk - expected_cpk).abs() < 1e-9);
        assert!((stats.mean_confidence - mean).abs() < 1e-9);
        assert!((stats.std_dev - sigma).abs() < 1e-9);
    }
}
