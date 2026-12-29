//! Deterministic, explainable Best-Node Auto-Selection Engine for Vectra.
//!
//! Design goals:
//! - Strictly excludes failed, timed-out, untested, expired, or repeatedly failing nodes.
//! - Uses simple, transparent effective latency calculation (honest single-sample latency when
//!   only one test exists; weighted recent average + mild instability penalty when multiple samples exist).
//! - Applies hysteresis & cooldown when the current node is still healthy to avoid needless flapping,
//!   while immediately bypassing cooldown whenever the current node becomes invalid or disappears.

use serde::Serialize;
use std::collections::HashMap;

/// Maximum age (10 minutes) before a delay measurement is considered stale for auto-selection.
pub const DELAY_EXPIRY_MS: i64 = 10 * 60 * 1000;

/// Minimum absolute latency improvement (ms) required to switch away from an already-healthy node.
pub const SWITCH_HYSTERESIS_MS: u32 = 35;

/// Minimum relative latency improvement (25% faster) required to switch away from an already-healthy node.
pub const SWITCH_IMPROVEMENT_RATIO: f64 = 0.25;

/// Minimum cooldown between routine auto-switches while the current node remains healthy (30 seconds).
pub const SWITCH_COOLDOWN_MS: i64 = 30 * 1000;

/// Nodes with this many or more consecutive failures are excluded from auto-selection.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 2;

/// Penalty (ms) added for each non-consecutive historical failure inside the recent 5-sample window.
const RECENT_FLAKINESS_PENALTY_MS: u32 = 40;

#[derive(Debug, Clone)]
pub struct NodeDelaySample {
    pub status: String, // "ok" | "timeout" | "error"
    pub delay_ms: Option<u32>,
    pub tested_at: i64,
}

#[derive(Debug, Clone)]
pub struct CandidateMetric {
    pub node_name: String,
    pub latest_status: String,
    pub latest_delay_ms: Option<u32>,
    pub latest_updated_at: i64,
    pub consecutive_failures: u32,
    /// Up to the last 5 completed samples (oldest -> newest).
    pub recent_samples: Vec<NodeDelaySample>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoSelectDecision {
    pub selected_node: String,
    pub delay_ms: u32,
    pub effective_ms: u32,
    pub kept_current: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoSelectError {
    NoCandidates,
    NoValidMeasurements,
    AllMeasurementsExpired,
}

/// Runtime snapshot exposed to the Vue frontend (Proxies + Overview) per profile.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSelectionSnapshot {
    pub profile_id: String,
    /// `"auto"` | `"manual"`
    pub mode: String,
    /// `"idle"` | `"selecting"` | `"selected"` | `"waiting_for_test"` | `"no_available"` | `"switch_failed"` | `"manual"`
    pub auto_status: String,
    pub target_group: Option<String>,
    /// Actual physical node currently active (NEVER the literal string "自动选择").
    pub active_node: Option<String>,
    pub active_node_delay_ms: Option<u32>,
    pub manual_node: Option<String>,
    pub auto_node: Option<String>,
    pub message: Option<String>,
    pub last_switched_at: Option<i64>,
}

/// Evaluates candidate nodes for a single profile and returns the best eligible node.
///
/// Rules (evaluated in strict order):
/// 1. Filter `eligible_node_names` against `metrics`:
///    - Exclude nodes missing from `metrics`, nodes with `latest_status != "ok"` or `delay_ms == 0`,
///      nodes with `consecutive_failures >= MAX_CONSECUTIVE_FAILURES`, and expired measurements
///      (`now_ms - latest_updated_at > DELAY_EXPIRY_MS`).
/// 2. Compute transparent `effective_ms` per valid candidate:
///    - If only 1 valid sample exists: `effective_ms = latest_delay_ms` (no fabricated stability claim).
///    - If >= 2 valid samples exist: `0.60 * latest + 0.40 * historical_ok_avg + recent_fail_count * 40ms`.
/// 3. Sort valid candidates by `(effective_ms, latest_delay_ms, node_name)`.
/// 4. Stability & hysteresis guard:
///    - If `current_node` is STILL in the valid candidate set:
///      - Keep `current_node` if within `SWITCH_COOLDOWN_MS` of `last_switch_at`.
///      - Keep `current_node` unless the best alternative is BOTH at least `35ms` faster AND `25%` faster.
///    - If `current_node` is absent, failed, expired, or deleted from the subscription:
///      - Immediately bypass cooldown and select the best valid candidate.
pub fn evaluate_best_node(
    eligible_node_names: &[String],
    metrics: &HashMap<String, CandidateMetric>,
    current_node: Option<&str>,
    last_switch_at: Option<i64>,
    now_ms: i64,
) -> Result<AutoSelectDecision, AutoSelectError> {
    if eligible_node_names.is_empty() {
        return Err(AutoSelectError::NoCandidates);
    }

    let mut saw_any_ok_but_expired = false;
    let mut scored: Vec<(String, u32, u32)> = Vec::new(); // (name, effective_ms, latest_delay_ms)

    for name in eligible_node_names {
        let Some(m) = metrics.get(name) else {
            continue;
        };

        // Step 1: Exclude unavailable, failed, timed-out, or repeatedly failing nodes
        if m.latest_status != "ok" || m.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
            continue;
        }
        let Some(latest_ms) = m.latest_delay_ms.filter(|&d| d > 0) else {
            continue;
        };

        // Exclude expired measurements
        if now_ms.saturating_sub(m.latest_updated_at) > DELAY_EXPIRY_MS {
            saw_any_ok_but_expired = true;
            continue;
        }

        // Step 2: Compute transparent effective latency
        let effective_ms = compute_effective_latency(m, latest_ms);
        scored.push((name.clone(), effective_ms, latest_ms));
    }

    if scored.is_empty() {
        return if saw_any_ok_but_expired {
            Err(AutoSelectError::AllMeasurementsExpired)
        } else {
            Err(AutoSelectError::NoValidMeasurements)
        };
    }

    // Step 3: Deterministic sort (lowest effective latency, then lowest current delay, then name)
    scored.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)).then_with(|| a.0.cmp(&b.0)));

    let (best_name, best_eff, best_latest) = scored[0].clone();

    // Step 4: Keep healthy current node if within cooldown or difference is insignificant
    if let Some(cur_name) = current_node {
        if let Some((_, cur_eff, cur_latest)) = scored.iter().find(|(n, _, _)| n == cur_name) {
            if best_name == cur_name {
                return Ok(AutoSelectDecision {
                    selected_node: cur_name.to_string(),
                    delay_ms: *cur_latest,
                    effective_ms: *cur_eff,
                    kept_current: true,
                    reason: format!("当前节点 {} 已是最优可用节点（{} ms）", cur_name, cur_latest),
                });
            }

            // Cooldown protection while current node is still healthy
            if let Some(prev_ts) = last_switch_at {
                if now_ms.saturating_sub(prev_ts) < SWITCH_COOLDOWN_MS {
                    return Ok(AutoSelectDecision {
                        selected_node: cur_name.to_string(),
                        delay_ms: *cur_latest,
                        effective_ms: *cur_eff,
                        kept_current: true,
                        reason: format!(
                            "当前节点 {} 仍可用（{} ms），处于切换冷却期内保持不变",
                            cur_name, cur_latest
                        ),
                    });
                }
            }

            // Hysteresis: avoid switching for tiny latency differences
            let abs_gain = cur_eff.saturating_sub(best_eff);
            let rel_gain = if *cur_eff > 0 {
                abs_gain as f64 / (*cur_eff as f64)
            } else {
                0.0
            };
            if abs_gain < SWITCH_HYSTERESIS_MS || rel_gain < SWITCH_IMPROVEMENT_RATIO {
                return Ok(AutoSelectDecision {
                    selected_node: cur_name.to_string(),
                    delay_ms: *cur_latest,
                    effective_ms: *cur_eff,
                    kept_current: true,
                    reason: format!(
                        "当前节点 {} 延迟相近（{} ms vs {} ms），保持当前连接稳定",
                        cur_name, cur_latest, best_latest
                    ),
                });
            }

            return Ok(AutoSelectDecision {
                selected_node: best_name.clone(),
                delay_ms: best_latest,
                effective_ms: best_eff,
                kept_current: false,
                reason: format!(
                    "节点 {} 表现明显更优（{} ms vs {} ms），自动切换",
                    best_name, best_latest, cur_latest
                ),
            });
        }
    }

    // Current node was unset, failed, timed out, expired, or removed -> switch immediately
    Ok(AutoSelectDecision {
        selected_node: best_name.clone(),
        delay_ms: best_latest,
        effective_ms: best_eff,
        kept_current: false,
        reason: format!("已自动选择可用且延迟较低的节点 {}（{} ms）", best_name, best_latest),
    })
}

fn compute_effective_latency(metric: &CandidateMetric, latest_ms: u32) -> u32 {
    let ok_delays: Vec<u32> = metric
        .recent_samples
        .iter()
        .filter(|s| s.status == "ok")
        .filter_map(|s| s.delay_ms.filter(|&d| d > 0))
        .collect();

    let recent_fail_count = metric
        .recent_samples
        .iter()
        .filter(|s| s.status != "ok")
        .count() as u32;

    if ok_delays.len() <= 1 {
        // Honest single-sample evaluation: do not pretend we have long-term stability data
        return latest_ms.saturating_add(recent_fail_count.saturating_mul(RECENT_FLAKINESS_PENALTY_MS));
    }

    let sum: u64 = ok_delays.iter().map(|&d| d as u64).sum();
    let avg = (sum as f64) / (ok_delays.len() as f64);
    let weighted = (latest_ms as f64) * 0.60 + avg * 0.40;
    (weighted.round() as u32)
        .saturating_add(recent_fail_count.saturating_mul(RECENT_FLAKINESS_PENALTY_MS))
}
