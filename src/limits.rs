//! The plan limits, as the engine reports them after every request.
use crate::clock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Brain stops here and leaves the rest of the plan to the user.
pub const FIVE_MAX: f64 = 0.70;
pub const WEEK_MAX: f64 = 0.80;

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used: f64,
    pub resets: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub five: Window,
    pub week: Window,
    /// The plan itself refused the last request.
    #[serde(default)]
    pub refused: bool,
}

impl Usage {
    pub fn from_event(event: &Value) -> Option<Self> {
        let info = event.get("rate_limit_info")?;
        let window = |name: &str| {
            let w = info.get("unifiedWindows")?.get(name)?;
            Some(Window { used: w.get("utilization")?.as_f64()?, resets: w.get("resetsAt")?.as_u64()? })
        };
        Some(Self {
            five: window("five_hour")?,
            week: window("seven_day").unwrap_or_default(),
            refused: info.get("status").and_then(Value::as_str) == Some("rejected"),
        })
    }

    pub fn load() -> Self {
        std::fs::read(crate::runs().join("usage.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .unwrap_or_default()
            .fresh(clock::now())
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(crate::runs());
        let _ = std::fs::write(crate::runs().join("usage.json"), serde_json::to_vec(self).unwrap_or_default());
    }

    /// A window whose reset has passed is empty again.
    pub fn fresh(mut self, now: u64) -> Self {
        for w in [&mut self.five, &mut self.week] {
            if w.resets <= now {
                w.used = 0.0;
                self.refused = false;
            }
        }
        self
    }

    /// When Brain may work again, if it has to wait now.
    pub fn wait_until(&self) -> Option<u64> {
        let mut until = None;
        if self.refused || self.five.used >= FIVE_MAX {
            until = Some(self.five.resets);
        }
        if self.week.used >= WEEK_MAX {
            until = until.max(Some(self.week.resets));
        }
        until.map(|t| t + 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(five: f64, week: f64) -> Usage {
        Usage { five: Window { used: five, resets: 100 }, week: Window { used: week, resets: 900 }, refused: false }
    }

    #[test]
    fn event_is_read() {
        let event = serde_json::json!({"rate_limit_info": {"status": "allowed", "unifiedWindows": {
            "five_hour": {"utilization": 0.36, "resetsAt": 100}, "seven_day": {"utilization": 0.42, "resetsAt": 900}}}});
        assert_eq!(Usage::from_event(&event), Some(usage(0.36, 0.42)));
        assert_eq!(Usage::from_event(&serde_json::json!({})), None);
    }

    #[test]
    fn waits_only_over_the_line() {
        assert_eq!(usage(0.69, 0.79).wait_until(), None);
        assert_eq!(usage(0.70, 0.10).wait_until(), Some(160));
        assert_eq!(usage(0.70, 0.80).wait_until(), Some(960));
        assert_eq!(Usage { refused: true, ..usage(0.1, 0.1) }.wait_until(), Some(160));
        assert_eq!(Usage { refused: true, ..usage(0.9, 0.1) }.fresh(200).wait_until(), None);
    }
}
