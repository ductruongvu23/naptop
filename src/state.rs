use crate::limits::TOO_MUCH;
use std::time::{Duration, Instant};

pub const REST_AFTER: Duration = Duration::from_secs(10);
pub const REBUILD_WINDOW: Duration = Duration::from_secs(60);
pub const REBUILD_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(15),
]; // a driver update needs several seconds

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reasons {
    pub covered: bool,
    pub fullscreen: bool,
    pub locked: bool,
    pub display_off: bool,
    pub battery: bool,
    pub user_paused: bool,
}

impl Reasons {
    fn unseen(self) -> bool {
        self.covered || self.fullscreen || self.locked || self.display_off
    }

    fn any(self) -> bool {
        self.unseen() || self.battery || self.user_paused
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Open,
    Play,
    Pause,
    Close,
    Drop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    Playing,
    Resting,
    UserPaused,
    Missing,
    Failed(i32),
    Unsupported,
}

impl Status {
    pub fn encode(self, paused: bool) -> isize {
        const { assert!(usize::BITS >= 64) };
        let (tag, code): (u64, u32) = match self {
            Status::Off => (1, 0),
            Status::Playing => (2, 0),
            Status::Resting => (3, 0),
            Status::UserPaused => (4, 0),
            Status::Missing => (5, 0),
            Status::Failed(c) => (6, c as u32),
            Status::Unsupported => (7, 0),
        };
        // Non-zero tag ensures 0 remains reserved for "no reply" from SendMessageTimeoutW.
        let bits = tag | (u64::from(paused) << 3) | (u64::from(code) << 32);
        bits as isize
    }

    pub fn decode(raw: isize) -> Option<(Status, bool)> {
        if raw == 0 {
            return None;
        }
        let bits = raw as u64;
        if (bits & 0xFFFF_FFF0) != 0 {
            return None;
        }
        let tag = bits & 0x7;
        let paused = (bits & 0x8) != 0;
        let code = (bits >> 32) as u32 as i32;
        let status = match tag {
            1 if code == 0 => Status::Off,
            2 if code == 0 => Status::Playing,
            3 if code == 0 => Status::Resting,
            4 if code == 0 => Status::UserPaused,
            5 if code == 0 => Status::Missing,
            6 => Status::Failed(code),
            7 if code == 0 => Status::Unsupported,
            _ => return None,
        };
        Some((status, paused))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Off,
    Playing,
    Paused {
        since: Instant,
    },
    Resting,
    Retrying {
        at: Instant,
    },
    /// Nothing on screen yet: opens as soon as it can be seen, even paused, to have a picture.
    Waiting,
    Missing,
    Failed(i32),
}

#[derive(Debug)]
pub struct Machine {
    phase: Phase,
    failures: Vec<Instant>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    pub fn new() -> Machine {
        Machine {
            phase: Phase::Off,
            failures: Vec::new(),
        }
    }

    pub fn waiting() -> Machine {
        Machine {
            phase: Phase::Waiting,
            failures: Vec::new(),
        }
    }

    pub fn set_video(&mut self, present: bool) -> Action {
        self.failures.clear();
        if present {
            self.phase = Phase::Playing;
            Action::Open
        } else {
            let was_off = matches!(self.phase, Phase::Off);
            self.phase = Phase::Off;
            if was_off {
                Action::Nothing
            } else {
                Action::Drop
            }
        }
    }

    /// The picture that is left from before the rest is out of date.
    pub fn renew(&mut self) {
        if matches!(self.phase, Phase::Resting) {
            self.phase = Phase::Waiting;
        }
    }

    pub fn update(&mut self, reasons: Reasons, now: Instant) -> Action {
        let hidden = reasons.any();
        match self.phase {
            Phase::Off | Phase::Missing | Phase::Failed(_) => Action::Nothing,
            Phase::Playing => {
                if hidden {
                    self.phase = Phase::Paused { since: now };
                    Action::Pause
                } else {
                    Action::Nothing
                }
            }
            Phase::Paused { since } => {
                if !hidden {
                    self.phase = Phase::Playing;
                    Action::Play
                } else if now.saturating_duration_since(since) >= REST_AFTER {
                    self.phase = Phase::Resting;
                    Action::Close
                } else {
                    Action::Nothing
                }
            }
            Phase::Resting => {
                if hidden {
                    Action::Nothing
                } else {
                    self.phase = Phase::Playing;
                    Action::Open
                }
            }
            Phase::Retrying { at } => {
                if now < at {
                    Action::Nothing
                } else if reasons.unseen() {
                    self.phase = Phase::Waiting;
                    Action::Drop
                } else {
                    self.phase = Phase::Playing;
                    Action::Open
                }
            }
            Phase::Waiting => {
                if reasons.unseen() {
                    Action::Nothing
                } else {
                    self.phase = Phase::Playing;
                    Action::Open
                }
            }
        }
    }

    pub fn failed(&mut self, missing: bool, code: i32, now: Instant) -> Action {
        if matches!(self.phase, Phase::Off) {
            return Action::Nothing;
        }
        if missing {
            self.failures.clear();
            self.phase = Phase::Missing;
            return Action::Drop;
        }
        self.failures
            .retain(|&ts| now.saturating_duration_since(ts) < REBUILD_WINDOW);
        let wait = REBUILD_WAITS.get(self.failures.len());
        let Some(&wait) = wait.filter(|_| code != TOO_MUCH.0) else {
            self.phase = Phase::Failed(code);
            return Action::Drop;
        };
        self.failures.push(now);
        self.phase = Phase::Retrying { at: now + wait };
        Action::Close
    }

    pub fn next_check(&self) -> Option<Instant> {
        match self.phase {
            Phase::Paused { since } => Some(since + REST_AFTER),
            Phase::Retrying { at } => Some(at),
            _ => None,
        }
    }

    pub fn status(&self, user_paused: bool) -> Status {
        match self.phase {
            Phase::Off => Status::Off,
            Phase::Playing => Status::Playing,
            Phase::Paused { .. } | Phase::Resting | Phase::Retrying { .. } | Phase::Waiting => {
                if user_paused {
                    Status::UserPaused
                } else {
                    Status::Resting
                }
            }
            Phase::Missing => Status::Missing,
            Phase::Failed(code) => Status::Failed(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> Machine {
        let mut m = Machine::new();
        assert_eq!(m.set_video(true), Action::Open);
        m
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn every_reason_pauses_and_clearing_it_plays() {
        let t = Instant::now();
        let none = Reasons::default();
        for r in [
            Reasons {
                covered: true,
                ..none
            },
            Reasons {
                fullscreen: true,
                ..none
            },
            Reasons {
                locked: true,
                ..none
            },
            Reasons {
                display_off: true,
                ..none
            },
            Reasons {
                battery: true,
                ..none
            },
            Reasons {
                user_paused: true,
                ..none
            },
        ] {
            let mut m = playing();
            assert_eq!(m.update(r, t), Action::Pause);
            assert_eq!(m.update(r, t + secs(3)), Action::Nothing);
            assert_eq!(m.update(none, t + secs(4)), Action::Play);
        }
    }

    #[test]
    fn rests_after_ten_seconds_even_if_the_reason_changes() {
        let t = Instant::now();
        let (covered, locked) = (
            Reasons {
                covered: true,
                ..Default::default()
            },
            Reasons {
                locked: true,
                ..Default::default()
            },
        );
        let mut m = playing();
        m.update(covered, t);
        assert_eq!(m.next_check(), Some(t + secs(10)));
        assert_eq!(m.update(locked, t + secs(9)), Action::Nothing);
        assert_eq!(m.update(locked, t + secs(10)), Action::Close);
        assert_eq!((m.next_check(), m.status(false)), (None, Status::Resting));
        assert_eq!(m.update(Reasons::default(), t + secs(60)), Action::Open);
    }

    #[test]
    fn new_settings_are_shown_even_while_the_person_keeps_it_paused() {
        let t = Instant::now();
        let paused = Reasons {
            user_paused: true,
            ..Default::default()
        };
        let mut m = playing();
        m.renew();
        assert_eq!(m.update(Reasons::default(), t), Action::Nothing);
        m.update(paused, t);
        assert_eq!(m.update(paused, t + secs(10)), Action::Close);
        m.renew();
        let covered = Reasons {
            covered: true,
            ..paused
        };
        assert_eq!(m.update(covered, t + secs(11)), Action::Nothing);
        assert_eq!(m.update(paused, t + secs(12)), Action::Open);
        assert_eq!(m.update(paused, t + secs(12)), Action::Pause);
    }

    #[test]
    fn broken_player_is_rebuilt_three_times_a_minute() {
        let t = Instant::now();
        let mut m = playing();
        for (fails, wait) in [(0, 1), (1, 5), (6, 15)] {
            assert_eq!(m.failed(false, 7, t + secs(fails)), Action::Close);
            assert_eq!(m.next_check(), Some(t + secs(fails + wait)));
            assert_eq!(
                m.update(Reasons::default(), t + secs(fails + wait)),
                Action::Open
            );
        }
        assert_eq!(m.failed(false, 7, t + secs(21)), Action::Drop);
        assert_eq!(m.status(false), Status::Failed(7));
    }

    #[test]
    fn a_wallpaper_that_needs_more_than_it_may_take_stops_at_once() {
        let mut m = playing();
        assert_eq!(m.failed(false, TOO_MUCH.0, Instant::now()), Action::Drop);
        assert_eq!(m.status(false), Status::Failed(TOO_MUCH.0));
    }

    #[test]
    fn missing_file_drops_at_once_and_can_come_back() {
        let mut m = playing();
        assert_eq!(m.failed(true, 2, Instant::now()), Action::Drop);
        assert_eq!(m.status(false), Status::Missing);
        assert_eq!(m.set_video(true), Action::Open);
    }

    #[test]
    fn status_survives_a_window_message() {
        use Status::*;
        for s in [
            Off,
            Playing,
            Resting,
            UserPaused,
            Missing,
            Failed(0x887A0005_u32 as i32),
            Unsupported,
        ] {
            for paused in [false, true] {
                assert_eq!(Status::decode(s.encode(paused)), Some((s, paused)));
            }
        }
        assert_eq!(Status::decode(0), None);
    }

    #[test]
    fn removing_the_video_drops_it_in_any_phase() {
        let t = Instant::now();
        let covered = Reasons {
            covered: true,
            ..Default::default()
        };

        // Playing
        let mut m = playing();
        assert_eq!(m.set_video(false), Action::Drop);
        assert_eq!(m.update(Reasons::default(), t), Action::Nothing);

        // Paused
        let mut m = playing();
        assert_eq!(m.update(covered, t), Action::Pause);
        assert_eq!(m.status(true), Status::UserPaused);
        assert_eq!(m.set_video(false), Action::Drop);
        assert_eq!(m.update(Reasons::default(), t + secs(1)), Action::Nothing);

        // Resting
        let mut m = playing();
        assert_eq!(m.update(covered, t), Action::Pause);
        assert_eq!(m.update(covered, t + secs(10)), Action::Close);
        assert_eq!(m.status(true), Status::UserPaused);
        assert_eq!(m.set_video(false), Action::Drop);
        assert_eq!(m.update(Reasons::default(), t + secs(11)), Action::Nothing);
    }

    #[test]
    fn failures_older_than_a_minute_are_forgotten() {
        let t = Instant::now();
        let mut m = playing();
        for (fails, wait) in [(0, 1), (1, 5), (6, 15)] {
            assert_eq!(m.failed(false, 7, t + secs(fails)), Action::Close);
            assert_eq!(
                m.update(Reasons::default(), t + secs(fails + wait)),
                Action::Open
            );
        }
        assert_eq!(m.failed(false, 7, t + secs(70)), Action::Close);
        assert_eq!(m.next_check(), Some(t + secs(71)));
    }

    #[test]
    fn failure_while_hidden_waits_until_visible() {
        let t = Instant::now();
        let covered = Reasons {
            covered: true,
            ..Default::default()
        };
        let mut m = playing();
        assert_eq!(m.failed(false, 7, t), Action::Close);
        assert_eq!(m.update(covered, t + secs(1)), Action::Drop);
        assert_eq!(m.update(covered, t + secs(2)), Action::Nothing);
        assert_eq!((m.next_check(), m.status(false)), (None, Status::Resting));
        assert_eq!(m.update(Reasons::default(), t + secs(30)), Action::Open);
    }

    #[test]
    fn nothing_is_opened_before_it_can_be_seen() {
        let t = Instant::now();
        let paused = Reasons {
            user_paused: true,
            ..Default::default()
        };
        let mut m = Machine::waiting();
        for unseen in [
            Reasons {
                covered: true,
                ..paused
            },
            Reasons {
                fullscreen: true,
                ..paused
            },
            Reasons {
                locked: true,
                ..paused
            },
            Reasons {
                display_off: true,
                ..paused
            },
        ] {
            assert_eq!(m.update(unseen, t), Action::Nothing);
        }
        assert_eq!((m.next_check(), m.status(false)), (None, Status::Resting));
        // Paused by the person, but visible: open it for its first picture, then pause at once.
        assert_eq!(m.update(paused, t), Action::Open);
        assert_eq!(m.update(paused, t), Action::Pause);
        assert_eq!(m.update(paused, t), Action::Nothing);
    }

    #[test]
    fn on_battery_it_shows_a_still_picture_and_then_rests() {
        let t = Instant::now();
        let battery = Reasons {
            battery: true,
            ..Default::default()
        };
        // The wallpaper can be seen, so it needs its first picture even without a power cable.
        let mut m = Machine::waiting();
        assert_eq!(m.update(battery, t), Action::Open);
        assert_eq!(m.update(battery, t), Action::Pause);
        assert_eq!(m.update(battery, t + secs(10)), Action::Close);
        assert_eq!(m.status(false), Status::Resting);
        assert_eq!(m.update(Reasons::default(), t + secs(11)), Action::Open);
    }
}
