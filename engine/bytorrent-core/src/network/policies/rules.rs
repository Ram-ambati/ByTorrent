// Network policy & hard cellular quota enforcer.
//
// Sits BELOW the multi-network scheduler so mobile data budgets, speed caps,
// battery-saver rules, and mode preferences are enforced consistently across
// all peer requests, tracker announces, and seeding.

use crate::network::transport::NetworkKind;

/// User-selected network preference mode.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum NetworkMode {
    /// Use unmetered networks only (Wi-Fi / Ethernet); never Cellular.
    WifiOnly,
    /// Use Cellular only.
    CellularOnly,
    /// Prefer Wi-Fi/Ethernet; allow Cellular only when no unmetered network is available.
    WifiPreferred,
    /// Use Wi-Fi, Cellular, and Ethernet simultaneously (subject to quotas/battery).
    Combined,
}

/// Cellular data-budget status.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum QuotaState {
    Ok,
    Warning,
    Exhausted,
}

/// Decision returned by `PolicyEngine` with a human-readable reason for the UI.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum PolicyDecision {
    Allow { max_bps: Option<u64> },
    Deny(&'static str),
}

impl PolicyDecision {
    pub fn is_allowed(self) -> bool {
        matches!(self, PolicyDecision::Allow { .. })
    }
}

/// Configurable user policy for multi-network downloading.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkPolicy {
    pub mode: NetworkMode,
    /// Hard cellular limit in bytes (e.g., 2 * 1024^3 for 2 GB/day). `None` = unlimited.
    pub cellular_quota_bytes: Option<u64>,
    /// Fraction of `cellular_quota_bytes` that triggers `QuotaState::Warning` (default 0.80).
    pub cellular_warn_ratio: f64,
    /// Optional cellular download speed cap in bytes/sec.
    pub cellular_speed_cap_bps: Option<u64>,
    /// When true, avoid boosting with cellular if an unmetered network is already available.
    pub battery_saver: bool,
    /// Default false so seeding never silently burns mobile data.
    pub allow_seeding_on_cellular: bool,
}

impl Default for NetworkPolicy {
    fn default() -> Self {
        Self {
            mode: NetworkMode::Combined,
            cellular_quota_bytes: None,
            cellular_warn_ratio: 0.80,
            cellular_speed_cap_bps: None,
            battery_saver: false,
            allow_seeding_on_cellular: false,
        }
    }
}

impl NetworkPolicy {
    /// Checks the current cellular quota state against `used_metered_bytes`.
    pub fn quota_state(&self, used_metered_bytes: u64) -> QuotaState {
        let Some(limit) = self.cellular_quota_bytes else {
            return QuotaState::Ok;
        };
        if used_metered_bytes >= limit {
            return QuotaState::Exhausted;
        }
        let warn_at = (limit as f64 * self.cellular_warn_ratio.clamp(0.0, 1.0)) as u64;
        if used_metered_bytes >= warn_at {
            QuotaState::Warning
        } else {
            QuotaState::Ok
        }
    }

    /// Evaluates whether the scheduler may dispatch new download work on this network.
    pub fn evaluate_download(
        &self,
        kind: NetworkKind,
        available: bool,
        metered: bool,
        has_unmetered_available: bool,
        used_metered_bytes: u64,
    ) -> PolicyDecision {
        if !available {
            return PolicyDecision::Deny("Network unavailable");
        }

        let is_cellular_like = kind == NetworkKind::Cellular || metered;

        match self.mode {
            NetworkMode::WifiOnly if is_cellular_like => {
                return PolicyDecision::Deny("Wi-Fi only mode");
            }
            NetworkMode::CellularOnly if !is_cellular_like => {
                return PolicyDecision::Deny("Cellular only mode");
            }
            NetworkMode::WifiPreferred if is_cellular_like && has_unmetered_available => {
                return PolicyDecision::Deny("Unmetered network preferred");
            }
            NetworkMode::Combined
                if is_cellular_like && self.battery_saver && has_unmetered_available =>
            {
                return PolicyDecision::Deny("Battery saver paused cellular boost");
            }
            _ => {}
        }

        if is_cellular_like && self.quota_state(used_metered_bytes) == QuotaState::Exhausted {
            return PolicyDecision::Deny("Cellular quota exhausted");
        }

        let max_bps = if is_cellular_like {
            self.cellular_speed_cap_bps
        } else {
            None
        };
        PolicyDecision::Allow { max_bps }
    }

    /// Returns `false` if this path is currently over its configured speed cap.
    pub fn within_speed_cap(
        &self,
        kind: NetworkKind,
        metered: bool,
        measured_bps: u64,
    ) -> bool {
        let is_cellular_like = kind == NetworkKind::Cellular || metered;
        if !is_cellular_like {
            return true;
        }
        match self.cellular_speed_cap_bps {
            Some(cap) => measured_bps < cap,
            None => true,
        }
    }

    /// Whether uploading/seeding is allowed on this network path.
    pub fn allow_upload(&self, kind: NetworkKind, metered: bool, used_metered_bytes: u64) -> bool {
        let is_cellular_like = kind == NetworkKind::Cellular || metered;
        if !is_cellular_like {
            return true;
        }
        self.allow_seeding_on_cellular
            && self.quota_state(used_metered_bytes) != QuotaState::Exhausted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_modes_and_hard_cellular_quota() {
        let mut p = NetworkPolicy {
            mode: NetworkMode::Combined,
            cellular_quota_bytes: Some(1_000),
            cellular_warn_ratio: 0.8,
            cellular_speed_cap_bps: Some(500_000),
            battery_saver: false,
            allow_seeding_on_cellular: false,
        };

        assert_eq!(p.quota_state(500), QuotaState::Ok);
        assert_eq!(p.quota_state(800), QuotaState::Warning);
        assert_eq!(p.quota_state(1_000), QuotaState::Exhausted);

        // Under quota: allowed with speed cap.
        assert_eq!(
            p.evaluate_download(NetworkKind::Cellular, true, true, true, 500),
            PolicyDecision::Allow {
                max_bps: Some(500_000)
            }
        );
        // At quota: hard stop on cellular, Wi-Fi continues!
        assert_eq!(
            p.evaluate_download(NetworkKind::Cellular, true, true, true, 1_000),
            PolicyDecision::Deny("Cellular quota exhausted")
        );
        assert_eq!(
            p.evaluate_download(NetworkKind::Wifi, true, false, true, 1_000),
            PolicyDecision::Allow { max_bps: None }
        );

        // Battery saver disables dual-radio cellular boost only when Wi-Fi is up.
        p.battery_saver = true;
        assert_eq!(
            p.evaluate_download(NetworkKind::Cellular, true, true, true, 0),
            PolicyDecision::Deny("Battery saver paused cellular boost")
        );
        assert!(p
            .evaluate_download(NetworkKind::Cellular, true, true, false, 0)
            .is_allowed());

        // Speed cap check & seeding default-off on cellular.
        assert!(p.within_speed_cap(NetworkKind::Cellular, true, 400_000));
        assert!(!p.within_speed_cap(NetworkKind::Cellular, true, 500_000));
        assert!(!p.allow_upload(NetworkKind::Cellular, true, 0));
        assert!(p.allow_upload(NetworkKind::Wifi, false, 0));
    }

    #[test]
    fn enforces_wifi_only_and_wifi_preferred() {
        let wifi_only = NetworkPolicy {
            mode: NetworkMode::WifiOnly,
            ..Default::default()
        };
        assert!(!wifi_only
            .evaluate_download(NetworkKind::Cellular, true, true, false, 0)
            .is_allowed());
        assert!(wifi_only
            .evaluate_download(NetworkKind::Ethernet, true, false, true, 0)
            .is_allowed());

        let pref = NetworkPolicy {
            mode: NetworkMode::WifiPreferred,
            ..Default::default()
        };
        assert!(!pref
            .evaluate_download(NetworkKind::Cellular, true, true, true, 0)
            .is_allowed());
        assert!(pref
            .evaluate_download(NetworkKind::Cellular, true, true, false, 0)
            .is_allowed());
    }
}
