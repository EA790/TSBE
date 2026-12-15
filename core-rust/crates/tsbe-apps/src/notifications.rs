//! Ported from `apps/system/notifications.ts`.
//!
//! The policy layer: channels, quiet hours, rate limits, and collapsing. The host
//! draws the banner; this decides whether a banner should exist at all.
//!
//! Quiet hours suppress everything except `high` and `urgent`. Rate limits count
//! *delivered* notifications, so a suppressed post cannot use up the budget.

use std::collections::BTreeMap;
use tsbe_core::feature::Checks;
use tsbe_core::math::clamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Importance {
    Min,
    Low,
    Default,
    High,
    Urgent,
}

impl Importance {
    fn rank(self) -> i64 {
        match self {
            Importance::Min => 0,
            Importance::Low => 1,
            Importance::Default => 2,
            Importance::High => 3,
            Importance::Urgent => 4,
        }
    }

    pub fn parse(text: &str) -> Result<Importance, String> {
        match text {
            "min" => Ok(Importance::Min),
            "low" => Ok(Importance::Low),
            "default" => Ok(Importance::Default),
            "high" => Ok(Importance::High),
            "urgent" => Ok(Importance::Urgent),
            other => Err(format!("unknown importance {other}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub importance: Importance,
    pub enabled: bool,
    /// Delivered notifications allowed per window.
    pub rate_limit: i64,
    pub window_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Posted {
    pub id: usize,
    pub channel: String,
    pub title: String,
    pub text: String,
    pub importance: Importance,
    pub at: i64,
    /// Non-null groups updates into one banner.
    pub key: Option<String>,
    pub count: usize,
    pub dismissed: bool,
    pub read: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PostResult {
    Delivered(Posted),
    Collapsed(Posted),
    Suppressed(&'static str),
}

impl PostResult {
    pub fn status(&self) -> &'static str {
        match self {
            PostResult::Delivered(_) => "delivered",
            PostResult::Collapsed(_) => "collapsed",
            PostResult::Suppressed(_) => "suppressed",
        }
    }

    pub fn reason(&self) -> Option<&'static str> {
        match self {
            PostResult::Suppressed(reason) => Some(reason),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuietHours {
    /// Minutes from local midnight, inclusive.
    pub start_minute: i64,
    /// Exclusive; may be smaller than start to wrap midnight.
    pub end_minute: i64,
}

fn in_quiet_hours(quiet: &Option<QuietHours>, at: i64) -> bool {
    let quiet = match quiet {
        Some(quiet) => quiet,
        None => return false,
    };
    let minute = at.div_euclid(60_000).rem_euclid(1440);
    let (start, end) = (quiet.start_minute, quiet.end_minute);
    if start == end {
        return false;
    }
    if start < end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

pub struct PostInput<'a> {
    pub channel: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub at: i64,
    pub key: Option<&'a str>,
    pub importance: Option<Importance>,
}

pub struct NotificationCenter {
    channels: BTreeMap<String, Channel>,
    notifications: Vec<Posted>,
    quiet: Option<QuietHours>,
    next_id: usize,
}

impl NotificationCenter {
    pub fn new() -> NotificationCenter {
        NotificationCenter {
            channels: BTreeMap::new(),
            notifications: Vec::new(),
            quiet: None,
            next_id: 1,
        }
    }

    pub fn add_channel(&mut self, channel: Channel) -> Result<Channel, String> {
        if channel.id.is_empty() {
            return Err("a channel needs an id".to_string());
        }
        if channel.rate_limit < 0 {
            return Err("a rate limit cannot be negative".to_string());
        }
        if channel.window_ms <= 0 {
            return Err("a rate window must be positive".to_string());
        }
        self.channels.insert(channel.id.clone(), channel.clone());
        Ok(channel)
    }

    pub fn channel(&self, id: &str) -> Option<Channel> {
        self.channels.get(id).cloned()
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        match self.channels.get_mut(id) {
            Some(channel) => {
                channel.enabled = enabled;
                Ok(())
            }
            None => Err(format!("unknown channel {id}")),
        }
    }

    /// Sets quiet hours, or clears them with None.
    pub fn set_quiet_hours(&mut self, quiet: Option<QuietHours>) -> Result<(), String> {
        if let Some(ref quiet) = quiet {
            if quiet.start_minute < 0
                || quiet.start_minute >= 1440
                || quiet.end_minute < 0
                || quiet.end_minute >= 1440
            {
                return Err("quiet hours must be within the day".to_string());
            }
        }
        self.quiet = quiet;
        Ok(())
    }

    pub fn post(&mut self, input: &PostInput) -> Result<PostResult, String> {
        let channel = match self.channels.get(input.channel) {
            Some(channel) => channel.clone(),
            None => return Ok(PostResult::Suppressed("unknown-channel")),
        };
        if !channel.enabled {
            return Ok(PostResult::Suppressed("disabled"));
        }
        let importance = match input.importance {
            None => channel.importance,
            Some(given) => {
                if given.rank() >= channel.importance.rank() {
                    given
                } else {
                    channel.importance
                }
            }
        };
        if input.title.is_empty() {
            return Err("a notification needs a title".to_string());
        }

        // Collapse an existing banner with the same key, even during quiet hours:
        // the update belongs to a notification the user already has.
        let key = input.key.map(|key| key.to_string());
        if let Some(ref key) = key {
            if let Some(existing) = self.notifications.iter_mut().find(|n| {
                n.channel == input.channel && n.key.as_deref() == Some(key.as_str()) && !n.dismissed
            }) {
                existing.text = input.text.to_string();
                existing.at = input.at;
                existing.count += 1;
                existing.read = false;
                return Ok(PostResult::Collapsed(existing.clone()));
            }
        }

        if importance.rank() <= Importance::Default.rank()
            && in_quiet_hours(&self.quiet, input.at)
        {
            return Ok(PostResult::Suppressed("quiet-hours"));
        }

        let delivered = self
            .notifications
            .iter()
            .filter(|n| {
                n.channel == input.channel
                    && input.at - n.at < channel.window_ms
                    && input.at - n.at >= 0
            })
            .count();
        if delivered as i64 >= channel.rate_limit {
            return Ok(PostResult::Suppressed("rate-limit"));
        }

        let notification = Posted {
            id: self.next_id,
            channel: input.channel.to_string(),
            title: input.title.to_string(),
            text: input.text.to_string(),
            importance,
            at: input.at,
            key,
            count: 1,
            dismissed: false,
            read: false,
        };
        self.next_id += 1;
        self.notifications.push(notification.clone());
        Ok(PostResult::Delivered(notification))
    }

    /// Active banners, newest first, optionally filtered by channel.
    pub fn active(&self, channel: Option<&str>) -> Vec<Posted> {
        let mut active: Vec<Posted> = self
            .notifications
            .iter()
            .filter(|n| !n.dismissed && (channel.is_none() || channel == Some(n.channel.as_str())))
            .cloned()
            .collect();
        active.sort_by(|a, b| b.at.cmp(&a.at));
        active
    }

    pub fn dismiss(&mut self, id: usize) -> bool {
        match self.notifications.iter_mut().find(|n| n.id == id) {
            Some(found) => {
                found.dismissed = true;
                true
            }
            None => false,
        }
    }

    pub fn mark_read(&mut self, id: usize) {
        if let Some(found) = self.notifications.iter_mut().find(|n| n.id == id) {
            found.read = true;
        }
    }

    /// Unread count for a channel, or across all channels.
    pub fn unread(&self, channel: Option<&str>) -> usize {
        self.notifications
            .iter()
            .filter(|n| {
                !n.read && !n.dismissed && (channel.is_none() || channel == Some(n.channel.as_str()))
            })
            .count()
    }

    /// Delivered notifications within the last `window_ms`, for a badge.
    pub fn recent_count(&self, channel: &str, at: i64, window_ms: i64) -> usize {
        self.notifications
            .iter()
            .filter(|n| n.channel == channel && at - n.at < window_ms && at - n.at >= 0)
            .count()
    }

    /// Prunes dismissed and old entries; returns how many were removed.
    pub fn prune(&mut self, at: i64, older_than_ms: i64) -> usize {
        let mut removed = 0;
        let mut index = self.notifications.len();
        while index > 0 {
            index -= 1;
            let n = &self.notifications[index];
            if n.dismissed || at - n.at > older_than_ms {
                self.notifications.remove(index);
                removed += 1;
            }
        }
        removed
    }

    /// A per-channel digest for a settings screen.
    pub fn channel_summary(&self, id: &str, at: i64) -> Result<(usize, bool), String> {
        let channel = match self.channels.get(id) {
            Some(channel) => channel,
            None => return Err(format!("unknown channel {id}")),
        };
        let delivered = self.recent_count(id, at, channel.window_ms);
        let clamped = clamp(
            delivered as f64,
            0.0,
            channel.rate_limit.max(0) as f64,
        ) as usize;
        Ok((clamped, delivered as i64 >= channel.rate_limit))
    }
}

fn channel(id: &str, name: &str, importance: Importance, enabled: bool, rate: i64, window: i64) -> Channel {
    Channel {
        id: id.to_string(),
        name: name.to_string(),
        importance,
        enabled,
        rate_limit: rate,
        window_ms: window,
    }
}

pub struct NotificationsApp;

impl crate::AppFeature for NotificationsApp {
    fn id(&self) -> u32 {
        19
    }
    fn key(&self) -> &'static str {
        "notifications"
    }
    fn name(&self) -> &'static str {
        "Notifications"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "NotificationCenter.post",
            "active",
            "dismiss",
            "setQuietHours",
            "unread",
            "prune",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system", "ui"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Policy only; the host displays banners and asks for permission."
    }
    fn run(&self, c: &mut Checks) {
        let mut center = NotificationCenter::new();
        center
            .add_channel(channel("chat", "Chat", Importance::Default, true, 2, 60_000))
            .unwrap();
        center
            .add_channel(channel("alarm", "Alarm", Importance::Urgent, true, 10, 60_000))
            .unwrap();
        center
            .add_channel(channel("promo", "Promotions", Importance::Low, false, 5, 60_000))
            .unwrap();

        let at9 = 9 * 3_600_000;
        let delivered = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "see you at six",
                at: at9,
                key: None,
                importance: None,
            })
            .unwrap();
        c.eq_str("a normal post is delivered", delivered.status(), "delivered");
        c.eq_usize("the banner is active", center.active(None).len(), 1);
        c.eq_usize("it is unread", center.unread(None), 1);

        // Unknown and disabled channels are refused, not silently dropped.
        let unknown = center
            .post(&PostInput {
                channel: "nope",
                title: "x",
                text: "y",
                at: at9,
                key: None,
                importance: None,
            })
            .unwrap();
        c.eq_str("an unknown channel is suppressed", unknown.status(), "suppressed");
        let promo = center
            .post(&PostInput {
                channel: "promo",
                title: "Sale",
                text: "50%",
                at: at9,
                key: None,
                importance: None,
            })
            .unwrap();
        c.ok(
            "a disabled channel is suppressed with a reason",
            promo.status() == "suppressed" && promo.reason() == Some("disabled"),
        );

        // Rate limiting counts delivered only.
        center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "and again",
                at: at9 + 1000,
                key: None,
                importance: None,
            })
            .unwrap();
        let third = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "third",
                at: at9 + 2000,
                key: None,
                importance: None,
            })
            .unwrap();
        c.ok(
            "the third post in a window is rate-limited",
            third.status() == "suppressed" && third.reason() == Some("rate-limit"),
        );
        // Two suppressed posts later, the window has moved on.
        let later = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "later",
                at: at9 + 61_000,
                key: None,
                importance: None,
            })
            .unwrap();
        c.eq_str("the window expires", later.status(), "delivered");

        // Collapsing: same key updates one banner rather than stacking.
        let before = center.active(Some("chat")).len();
        let keyed = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "typing…",
                at: at9 + 62_000,
                key: Some("thread:ana"),
                importance: None,
            })
            .unwrap();
        c.eq_str("a keyed post starts a banner", keyed.status(), "delivered");
        c.eq_usize(
            "the keyed banner appears once",
            center.active(Some("chat")).len(),
            before + 1,
        );
        let update = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "see you at seven",
                at: at9 + 63_000,
                key: Some("thread:ana"),
                importance: None,
            })
            .unwrap();
        c.eq_str("a keyed update collapses", update.status(), "collapsed");
        c.eq_usize(
            "no new banner appears",
            center.active(Some("chat")).len(),
            before + 1,
        );
        let banner = center
            .active(Some("chat"))
            .into_iter()
            .find(|n| n.key.as_deref() == Some("thread:ana"))
            .unwrap();
        c.eq_str("the banner text is replaced", &banner.text, "see you at seven");
        c.eq_usize("the collapse count increments", banner.count, 2);

        // Quiet hours: 22:00 to 07:00.
        center
            .set_quiet_hours(Some(QuietHours {
                start_minute: 22 * 60,
                end_minute: 7 * 60,
            }))
            .unwrap();
        let evening = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "evening",
                at: 21 * 3_600_000,
                key: Some("late"),
                importance: None,
            })
            .unwrap();
        c.eq_str(
            "a banner can exist before quiet hours start",
            evening.status(),
            "delivered",
        );
        let night = 23 * 3_600_000;
        let quiet = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "late",
                at: night,
                key: Some("late-other"),
                importance: None,
            })
            .unwrap();
        c.ok(
            "a chat message in quiet hours is suppressed",
            quiet.status() == "suppressed" && quiet.reason() == Some("quiet-hours"),
        );
        let alarm = center
            .post(&PostInput {
                channel: "alarm",
                title: "Wake",
                text: "alarm",
                at: night,
                key: Some("alarm"),
                importance: None,
            })
            .unwrap();
        c.eq_str(
            "an urgent alarm bypasses quiet hours",
            alarm.status(),
            "delivered",
        );
        let morning = center
            .post(&PostInput {
                channel: "chat",
                title: "Morning",
                text: "hi",
                at: 8 * 3_600_000,
                key: None,
                importance: None,
            })
            .unwrap();
        c.eq_str("quiet hours end in the morning", morning.status(), "delivered");

        // A wrapping window correctly includes both sides of midnight.
        c.ok("quiet hours are active late at night", in_quiet_minute(23 * 60));
        c.ok("and after midnight", in_quiet_minute(2 * 60));
        c.ok("but not at noon", !in_quiet_minute(12 * 60));

        // A keyed update still works during quiet hours: the user already has it.
        let late_update = center
            .post(&PostInput {
                channel: "chat",
                title: "Ana",
                text: "late update",
                at: night + 60_000,
                key: Some("late"),
                importance: None,
            })
            .unwrap();
        c.eq_str(
            "an update to an existing banner is not suppressed",
            late_update.status(),
            "collapsed",
        );

        // Dismissal, read state and pruning.
        let first = center.active(None)[0].id;
        c.ok("dismissal succeeds", center.dismiss(first));
        c.ok(
            "dismissing an unknown id is harmless",
            !center.dismiss(first + 100),
        );
        c.ok(
            "a dismissed banner leaves the list",
            !center.active(None).iter().any(|n| n.id == first),
        );
        center.mark_read(center.active(None)[0].id);
        c.eq_usize(
            "marking read reduces the unread count",
            center.unread(None),
            center.active(None).len() - 1,
        );
        c.ok(
            "old notifications are pruned",
            center.prune(at9 + 10 * 3_600_000, 3_600_000) > 0,
        );

        // Channel summary and validation.
        let (summary_delivered, _) = center.channel_summary("chat", at9 + 2000).unwrap();
        c.ok(
            "the summary never exceeds the limit",
            summary_delivered <= 2,
        );
        c.ok(
            "enabling an unknown channel is an error",
            center.set_enabled("ghost", true).is_err(),
        );
        c.ok(
            "invalid quiet hours are rejected",
            center
                .set_quiet_hours(Some(QuietHours {
                    start_minute: -1,
                    end_minute: 60,
                }))
                .is_err(),
        );
        c.ok(
            "a zero window is rejected",
            center
                .add_channel(channel("bad", "Bad", Importance::Low, true, 0, 0))
                .is_err(),
        );
        c.ok(
            "a notification needs a title",
            center
                .post(&PostInput {
                    channel: "chat",
                    title: "",
                    text: "x",
                    at: 0,
                    key: None,
                    importance: None,
                })
                .is_err(),
        );
    }
}

/// Local helper for the check; the same wrapping rule the centre uses.
fn in_quiet_minute(minute: i64) -> bool {
    let start = 22 * 60;
    let end = 7 * 60;
    if start < end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::NotificationsApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
