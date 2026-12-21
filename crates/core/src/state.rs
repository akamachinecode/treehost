//! The states of an instance (one step in one worktree), and the moves between
//! them, as drawn in ADR-0033.
//!
//! The supervisor feeds every event through [`next`]; an event that does not
//! apply to the current state changes nothing and is only logged.

use crate::recipe::{Kind, StepId};
use serde::{Deserialize, Serialize};

/// Where an instance is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// Not running.
    Off,
    /// Asked to start, waiting for the steps it needs.
    Waiting,
    /// A step it needs failed; it starts when that step starts again.
    Blocked {
        /// The step that failed.
        by: StepId,
    },
    /// Its process runs, and its ready check has not passed yet.
    Starting,
    /// Its ready check passed: the steps that wait for it may start.
    Ready,
    /// A once-step that finished well.
    Done,
    /// It exited, did not get ready in time, or could not start.
    Failed {
        /// Why.
        reason: Failure,
    },
    /// Asked to stop; its process has not exited yet.
    Stopping,
}

/// Why an instance failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Failure {
    /// The process exited.
    Exited {
        /// Its exit status, if it had one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        /// The signal that ended it, on Unix.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
    },
    /// The ready check did not pass in time.
    TimedOut {
        /// How long Portplane waited.
        seconds: u64,
    },
    /// The process could not be started.
    Spawn {
        /// The system's error.
        message: String,
    },
}

/// What happened to an instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Someone asked it to start: an address was opened, a person clicked, an
    /// agent asked, or an action needs it.
    Start,
    /// Every step it needs is ready.
    NeedsReady,
    /// A step it needs failed.
    NeedFailed(StepId),
    /// Its ready check passed.
    ReadyCheckPassed,
    /// Its process exited.
    Exited {
        /// Exit status.
        code: Option<i32>,
        /// Signal, on Unix.
        signal: Option<i32>,
    },
    /// Its ready check did not pass in time.
    TimedOut {
        /// How long Portplane waited.
        seconds: u64,
    },
    /// Its process could not be started.
    SpawnFailed(String),
    /// Someone asked it to stop, its worktree was deleted, or it was idle.
    Stop,
}

impl State {
    /// Whether it has, or is about to have, a process.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            State::Waiting | State::Starting | State::Ready | State::Stopping
        )
    }

    /// Whether the steps that wait for it may start.
    pub fn lets_dependents_start(&self) -> bool {
        matches!(self, State::Ready | State::Done)
    }
}

/// The state after `event`, or `None` when the event does not apply.
pub fn next(state: &State, event: &Event, kind: Kind) -> Option<State> {
    use Event as E;
    use State as S;
    let exited = |code: &Option<i32>, signal: &Option<i32>| S::Failed {
        reason: Failure::Exited {
            code: *code,
            signal: *signal,
        },
    };
    Some(match (state, event) {
        (S::Off | S::Failed { .. } | S::Done | S::Blocked { .. }, E::Start) => S::Waiting,

        (S::Waiting, E::NeedsReady) => S::Starting,
        (S::Waiting, E::NeedFailed(by)) => S::Blocked { by: by.clone() },
        (S::Waiting, E::Stop) => S::Off,

        (S::Starting, E::ReadyCheckPassed) => S::Ready,
        (S::Starting | S::Ready, E::Exited { code: Some(0), .. }) if kind == Kind::Once => S::Done,
        (S::Starting | S::Ready, E::Exited { code, signal }) => exited(code, signal),
        (S::Starting, E::TimedOut { seconds }) => S::Failed {
            reason: Failure::TimedOut { seconds: *seconds },
        },
        (S::Starting, E::SpawnFailed(message)) => S::Failed {
            reason: Failure::Spawn {
                message: message.clone(),
            },
        },
        (S::Starting | S::Ready, E::Stop) => S::Stopping,

        (S::Stopping, E::Exited { .. }) => S::Off,

        (S::Blocked { .. } | S::Failed { .. } | S::Done, E::Stop) => S::Off,

        _ => return None,
    })
}

/// A worktree's state in one word, for its row: what the person needs to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Summary {
    /// Nothing runs.
    Off,
    /// Something is on its way up.
    Starting,
    /// Everything asked for is up.
    Running,
    /// Something failed or is blocked.
    Failed,
}

/// Sums up the states of a worktree's instances. A failure outweighs the rest,
/// then anything on its way up, then running.
pub fn summarize<'a>(states: impl IntoIterator<Item = &'a State>) -> Summary {
    let mut summary = Summary::Off;
    for s in states {
        let this = match s {
            State::Failed { .. } | State::Blocked { .. } => return Summary::Failed,
            State::Waiting | State::Starting => Summary::Starting,
            State::Ready => Summary::Running,
            State::Off | State::Done | State::Stopping => Summary::Off,
        };
        summary = match (summary, this) {
            (Summary::Starting, _) | (_, Summary::Starting) => Summary::Starting,
            (Summary::Running, _) | (_, Summary::Running) => Summary::Running,
            _ => Summary::Off,
        };
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: Kind, events: &[Event]) -> State {
        events
            .iter()
            .fold(State::Off, |s, e| next(&s, e, kind).unwrap_or(s))
    }

    #[test]
    fn a_service_starts_and_stops() {
        let s = run(
            Kind::Service,
            &[Event::Start, Event::NeedsReady, Event::ReadyCheckPassed],
        );
        assert_eq!(s, State::Ready);
        let s = next(&s, &Event::Stop, Kind::Service).unwrap();
        assert_eq!(s, State::Stopping);
        let s = next(
            &s,
            &Event::Exited {
                code: None,
                signal: Some(15),
            },
            Kind::Service,
        )
        .unwrap();
        assert_eq!(s, State::Off);
    }

    #[test]
    fn a_service_that_exits_fails_even_with_status_zero() {
        let s = run(
            Kind::Service,
            &[
                Event::Start,
                Event::NeedsReady,
                Event::ReadyCheckPassed,
                Event::Exited {
                    code: Some(0),
                    signal: None,
                },
            ],
        );
        assert!(matches!(s, State::Failed { .. }));
    }

    #[test]
    fn a_once_step_finishes() {
        let s = run(
            Kind::Once,
            &[
                Event::Start,
                Event::NeedsReady,
                Event::Exited {
                    code: Some(0),
                    signal: None,
                },
            ],
        );
        assert_eq!(s, State::Done);
        assert!(s.lets_dependents_start());
        let s = run(
            Kind::Once,
            &[
                Event::Start,
                Event::NeedsReady,
                Event::Exited {
                    code: Some(254),
                    signal: None,
                },
            ],
        );
        assert_eq!(
            s,
            State::Failed {
                reason: Failure::Exited {
                    code: Some(254),
                    signal: None
                }
            }
        );
    }

    #[test]
    fn a_failed_need_blocks_and_a_restart_unblocks() {
        let s = run(
            Kind::Service,
            &[Event::Start, Event::NeedFailed("api".into())],
        );
        assert_eq!(s, State::Blocked { by: "api".into() });
        assert_eq!(next(&s, &Event::Start, Kind::Service), Some(State::Waiting));
    }

    #[test]
    fn timeouts_and_spawn_errors_fail() {
        let s = run(
            Kind::Service,
            &[
                Event::Start,
                Event::NeedsReady,
                Event::TimedOut { seconds: 120 },
            ],
        );
        assert_eq!(
            s,
            State::Failed {
                reason: Failure::TimedOut { seconds: 120 }
            }
        );
        let s = run(
            Kind::Service,
            &[
                Event::Start,
                Event::NeedsReady,
                Event::SpawnFailed("no such file".into()),
            ],
        );
        assert!(matches!(
            s,
            State::Failed {
                reason: Failure::Spawn { .. }
            }
        ));
    }

    #[test]
    fn events_that_do_not_apply_change_nothing() {
        assert_eq!(
            next(&State::Off, &Event::ReadyCheckPassed, Kind::Service),
            None
        );
        assert_eq!(next(&State::Ready, &Event::Start, Kind::Service), None);
        assert_eq!(next(&State::Off, &Event::Stop, Kind::Service), None);
    }

    #[test]
    fn summaries() {
        let ready = State::Ready;
        let off = State::Off;
        let starting = State::Starting;
        let failed = State::Failed {
            reason: Failure::TimedOut { seconds: 1 },
        };
        assert_eq!(summarize([&off, &off]), Summary::Off);
        assert_eq!(summarize([&ready, &off]), Summary::Running);
        assert_eq!(summarize([&ready, &starting]), Summary::Starting);
        assert_eq!(summarize([&ready, &failed, &starting]), Summary::Failed);
        assert_eq!(summarize([&State::Done]), Summary::Off);
    }

    #[test]
    fn states_serialize_flat() {
        let s = State::Blocked { by: "api".into() };
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"state":"blocked","by":"api"}"#
        );
    }
}
