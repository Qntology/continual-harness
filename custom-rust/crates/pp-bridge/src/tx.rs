//! Action transactions: `queued -> started -> completed / fault / cancelled`.
//! Queue emptiness alone is never success: a post-action frame check is required when change is expected.

use crate::client::QueueStatus;
use pp_types::Button;
use pp_vision::DELTA_MOVE_TOL;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TxState {
    Queued,
    Started,
    /// Queue drained; waiting for a frame newer than `expected_frame_seq`.
    Draining,
    Completed,
    Fault,
    Cancelled,
}

impl TxState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TxState::Completed | TxState::Fault | TxState::Cancelled
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionTx {
    pub action_id: u64,
    pub generation: u64,
    pub expected_frame_seq: u64,
    pub buttons: Vec<Button>,
    pub expect_change: bool,
    pub state: TxState,
    pub fault: Option<String>,
}

#[derive(Debug, Default)]
pub struct ActionTransactionTracker {
    next_id: u64,
    generation: u64,
    txs: Vec<ActionTx>,
}

impl ActionTransactionTracker {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            generation: 1,
            txs: vec![],
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn begin(
        &mut self,
        buttons: Vec<Button>,
        expected_frame_seq: u64,
        expect_change: bool,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.txs.push(ActionTx {
            action_id: id,
            generation: self.generation,
            expected_frame_seq,
            buttons,
            expect_change,
            state: TxState::Queued,
            fault: None,
        });
        id
    }

    pub fn get(&self, id: u64) -> Option<&ActionTx> {
        self.txs.iter().find(|t| t.action_id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut ActionTx> {
        self.txs.iter_mut().find(|t| t.action_id == id)
    }

    /// F12 or a new plan: every in-flight action of older generations becomes stale/cancelled.
    pub fn invalidate_generation(&mut self) -> u64 {
        self.generation += 1;
        for t in self.txs.iter_mut().filter(|t| !t.state.is_terminal()) {
            t.state = TxState::Cancelled;
        }
        self.generation
    }

    pub fn is_stale(&self, id: u64) -> bool {
        self.get(id).map_or(true, |t| {
            t.generation != self.generation || t.state == TxState::Cancelled
        })
    }

    pub fn cancel(&mut self, id: u64) {
        if let Some(t) = self.get_mut(id) {
            if !t.state.is_terminal() {
                t.state = TxState::Cancelled;
            }
        }
    }

    /// Feed `/queue_status`. Applies to the oldest live transaction (the server queue is FIFO).
    pub fn on_queue_status(&mut self, q: &QueueStatus) {
        let busy = !q.queue_empty;
        let gen = self.generation;
        if let Some(t) = self
            .txs
            .iter_mut()
            .find(|t| !t.state.is_terminal() && t.generation == gen)
        {
            match (t.state, busy) {
                (TxState::Queued, true) => t.state = TxState::Started,
                (TxState::Started, false) => t.state = TxState::Draining,
                (TxState::Queued, false) => {
                    // drained before we ever saw it busy: still verify with a frame
                    t.state = TxState::Draining;
                }
                _ => {}
            }
        }
    }

    /// Post-action frame: `frame_seq` must be newer than expected; `delta` is the luma change vs pre-frame.
    pub fn on_post_frame(&mut self, id: u64, frame_seq: u64, delta: f32) {
        if let Some(t) = self.get_mut(id) {
            if t.state != TxState::Draining || frame_seq <= t.expected_frame_seq {
                return;
            }
            if t.expect_change && delta < DELTA_MOVE_TOL {
                t.state = TxState::Fault;
                t.fault = Some(format!(
                    "no visible change after action (delta {delta:.5} < {DELTA_MOVE_TOL})"
                ));
            } else {
                t.state = TxState::Completed;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(empty: bool) -> QueueStatus {
        QueueStatus {
            queue_empty: empty,
            queue_length: if empty { 0 } else { 2 },
            action_frames_remaining: 0,
            release_frames_remaining: 0,
        }
    }

    #[test]
    fn queue_drain_alone_is_not_success() {
        let mut t = ActionTransactionTracker::new();
        let id = t.begin(vec![Button::Up], 10, true);
        t.on_queue_status(&q(false));
        assert_eq!(t.get(id).unwrap().state, TxState::Started);
        t.on_queue_status(&q(true));
        assert_eq!(t.get(id).unwrap().state, TxState::Draining);
        // stale frame: ignored
        t.on_post_frame(id, 10, 0.5);
        assert_eq!(t.get(id).unwrap().state, TxState::Draining);
        // fresh frame but nothing changed -> fault
        t.on_post_frame(id, 11, 0.0);
        assert_eq!(t.get(id).unwrap().state, TxState::Fault);
        assert!(t
            .get(id)
            .unwrap()
            .fault
            .as_ref()
            .unwrap()
            .contains("no visible change"));
    }

    #[test]
    fn visible_change_completes_and_no_change_expected_completes() {
        let mut t = ActionTransactionTracker::new();
        let a = t.begin(vec![Button::Right], 1, true);
        let b = t.begin(vec![Button::Wait], 1, false);
        t.on_queue_status(&q(true));
        t.on_post_frame(a, 2, 0.05);
        assert_eq!(t.get(a).unwrap().state, TxState::Completed);
        // b still queued -> second status moves it
        t.on_queue_status(&q(true));
        t.on_post_frame(b, 2, 0.0);
        assert_eq!(t.get(b).unwrap().state, TxState::Completed);
    }

    #[test]
    fn new_generation_cancels_in_flight_actions() {
        let mut t = ActionTransactionTracker::new();
        let a = t.begin(vec![Button::A], 1, true);
        t.on_queue_status(&q(false));
        let g = t.invalidate_generation();
        assert_eq!(g, 2);
        assert_eq!(t.get(a).unwrap().state, TxState::Cancelled);
        assert!(t.is_stale(a));
        t.on_post_frame(a, 5, 1.0);
        assert_eq!(t.get(a).unwrap().state, TxState::Cancelled);
        let b = t.begin(vec![Button::B], 5, false);
        assert!(!t.is_stale(b));
    }
}
