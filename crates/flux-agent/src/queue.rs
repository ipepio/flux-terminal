//! In-memory inference scheduling for a single provider. No work is executed here.

use std::collections::VecDeque;

pub const MAX_QUEUE_LEN: usize = 32;
pub const MAX_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobId(u64);

impl JobId {
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    AwaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    pub id: JobId,
    pub session_id: u64,
    pub state: JobState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    Full,
    UnknownJob,
    InvalidTransition,
}

pub struct InferenceQueue {
    max_concurrency: usize,
    last_id: u64,
    live: VecDeque<Job>,
    // Keep a bounded terminal history without charging it against live capacity.
    recent: VecDeque<Job>,
}

impl Default for InferenceQueue {
    fn default() -> Self {
        Self::new(1)
    }
}

impl InferenceQueue {
    pub fn new(max_concurrency: usize) -> Self {
        Self {
            max_concurrency: max_concurrency.clamp(1, MAX_CONCURRENCY),
            last_id: 0,
            live: VecDeque::new(),
            recent: VecDeque::new(),
        }
    }

    pub fn max_concurrency(&self) -> usize {
        self.max_concurrency
    }

    /// Includes jobs awaiting approval: they reserve their slot so resuming
    /// an approved job cannot oversubscribe the provider.
    pub fn active_count(&self) -> usize {
        self.live.len() - self.queued_count()
    }

    pub fn queued_count(&self) -> usize {
        self.live
            .iter()
            .filter(|j| j.state == JobState::Queued)
            .count()
    }

    pub fn enqueue(&mut self, session_id: u64) -> Result<JobId, QueueError> {
        if self.live.len() >= MAX_QUEUE_LEN {
            return Err(QueueError::Full);
        }
        self.last_id = self.last_id.checked_add(1).ok_or(QueueError::Full)?;
        let id = JobId(self.last_id);
        self.live.push_back(Job {
            id,
            session_id,
            state: JobState::Queued,
        });
        Ok(id)
    }

    pub fn start_next(&mut self) -> Option<JobId> {
        if self.active_count() >= self.max_concurrency {
            return None;
        }
        let job = self.live.iter_mut().find(|j| j.state == JobState::Queued)?;
        job.state = JobState::Running;
        Some(job.id)
    }

    pub fn mark_awaiting_approval(&mut self, id: JobId) -> Result<(), QueueError> {
        let index = self.live_index(id)?;
        if self.live[index].state != JobState::Running {
            return Err(QueueError::InvalidTransition);
        }
        self.live[index].state = JobState::AwaitingApproval;
        Ok(())
    }

    pub fn resume_approved(&mut self, id: JobId) -> Result<(), QueueError> {
        let index = self.live_index(id)?;
        if self.live[index].state != JobState::AwaitingApproval {
            return Err(QueueError::InvalidTransition);
        }
        self.live[index].state = JobState::Running;
        Ok(())
    }

    pub fn finish(&mut self, id: JobId, ok: bool) -> Result<(), QueueError> {
        let index = self.live_index(id)?;
        if self.live[index].state != JobState::Running {
            return Err(QueueError::InvalidTransition);
        }
        self.retire(
            index,
            if ok {
                JobState::Completed
            } else {
                JobState::Failed
            },
        );
        Ok(())
    }

    pub fn cancel(&mut self, id: JobId) -> Result<(), QueueError> {
        let index = self.live_index(id)?;
        self.retire(index, JobState::Cancelled);
        Ok(())
    }

    pub fn cancel_session(&mut self, session_id: u64) -> usize {
        let mut count = 0;
        let mut index = 0;
        while index < self.live.len() {
            if self.live[index].session_id == session_id {
                self.retire(index, JobState::Cancelled);
                count += 1;
            } else {
                index += 1;
            }
        }
        count
    }

    /// Returns live jobs and the last `MAX_QUEUE_LEN` terminal jobs.
    pub fn state(&self, id: JobId) -> Option<JobState> {
        self.live
            .iter()
            .chain(&self.recent)
            .find(|j| j.id == id)
            .map(|j| j.state)
    }

    fn live_index(&self, id: JobId) -> Result<usize, QueueError> {
        self.live.iter().position(|j| j.id == id).ok_or_else(|| {
            if self.recent.iter().any(|j| j.id == id) {
                QueueError::InvalidTransition
            } else {
                QueueError::UnknownJob
            }
        })
    }

    fn retire(&mut self, index: usize, state: JobState) {
        let mut job = self
            .live
            .remove(index)
            .expect("index obtained from live queue");
        job.state = state;
        if self.recent.len() == MAX_QUEUE_LEN {
            self.recent.pop_front();
        }
        self.recent.push_back(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_at_concurrency_one() {
        let mut queue = InferenceQueue::default();
        let ids = [1, 2, 1].map(|session| queue.enqueue(session).unwrap());
        assert_eq!(ids.map(JobId::as_u64), [1, 2, 3]);
        for (i, id) in ids.into_iter().enumerate() {
            assert_eq!(queue.queued_count(), 3 - i);
            assert_eq!(queue.start_next(), Some(id));
            assert_eq!(queue.active_count(), 1);
            assert_eq!(queue.start_next(), None);
            queue.finish(id, true).unwrap();
        }
        assert_eq!(queue.start_next(), None);
        assert_eq!(queue.active_count(), 0);
    }

    #[test]
    fn concurrency_two_and_clamping() {
        assert_eq!(InferenceQueue::new(0).max_concurrency(), 1);
        assert_eq!(
            InferenceQueue::new(usize::MAX).max_concurrency(),
            MAX_CONCURRENCY
        );
        let mut queue = InferenceQueue::new(2);
        let [a, b, c] = [1, 2, 3].map(|session| queue.enqueue(session).unwrap());
        assert_eq!(queue.start_next(), Some(a));
        assert_eq!(queue.start_next(), Some(b));
        assert_eq!(queue.start_next(), None);
        queue.finish(b, false).unwrap();
        assert_eq!(queue.state(b), Some(JobState::Failed));
        assert_eq!(queue.start_next(), Some(c));
    }

    #[test]
    fn capacity_counts_all_live_states_and_bounds_history() {
        let mut queue = InferenceQueue::new(2);
        let ids: Vec<_> = (0..MAX_QUEUE_LEN)
            .map(|_| queue.enqueue(1).unwrap())
            .collect();
        queue.start_next();
        queue.mark_awaiting_approval(ids[0]).unwrap();
        queue.start_next();
        assert_eq!(queue.enqueue(1), Err(QueueError::Full));
        assert_eq!(queue.cancel_session(1), MAX_QUEUE_LEN);
        assert_eq!(queue.state(ids[0]), Some(JobState::Cancelled));
        let next = queue.enqueue(2).unwrap();
        assert_eq!(next.as_u64(), (MAX_QUEUE_LEN + 1) as u64);
        queue.cancel(next).unwrap();
        assert_eq!(queue.state(ids[0]), None);
    }

    #[test]
    fn approval_holds_slot_until_completion() {
        let mut queue = InferenceQueue::default();
        let a = queue.enqueue(1).unwrap();
        let b = queue.enqueue(1).unwrap();
        assert_eq!(queue.start_next(), Some(a));
        queue.mark_awaiting_approval(a).unwrap();
        assert_eq!(queue.state(a), Some(JobState::AwaitingApproval));
        assert_eq!(queue.start_next(), None);
        queue.resume_approved(a).unwrap();
        assert_eq!(queue.state(a), Some(JobState::Running));
        queue.finish(a, true).unwrap();
        assert_eq!(queue.state(a), Some(JobState::Completed));
        assert_eq!(queue.start_next(), Some(b));
    }

    #[test]
    fn session_cancellation_is_isolated() {
        let mut queue = InferenceQueue::new(3);
        let [a, b, c, d, e] = [1, 2, 1, 2, 1].map(|session| queue.enqueue(session).unwrap());
        for id in [a, b, c] {
            assert_eq!(queue.start_next(), Some(id));
        }
        queue.mark_awaiting_approval(a).unwrap();
        assert_eq!(queue.cancel_session(1), 3);
        assert_eq!(queue.cancel_session(1), 0);
        for id in [a, c, e] {
            assert_eq!(queue.state(id), Some(JobState::Cancelled));
        }
        assert_eq!(queue.state(b), Some(JobState::Running));
        assert_eq!(queue.state(d), Some(JobState::Queued));
        assert_eq!(queue.start_next(), Some(d));
    }

    #[test]
    fn rejects_invalid_transitions_and_unknown_ids() {
        let mut queue = InferenceQueue::default();
        let id = queue.enqueue(1).unwrap();
        let invalid = Err(QueueError::InvalidTransition);
        assert_eq!(queue.cancel(JobId(2)), Err(QueueError::UnknownJob));
        assert_eq!(queue.finish(id, true), invalid);
        assert_eq!(queue.mark_awaiting_approval(id), invalid);
        assert_eq!(queue.resume_approved(id), invalid);
        queue.start_next();
        queue.mark_awaiting_approval(id).unwrap();
        assert_eq!(queue.finish(id, true), invalid);
        queue.cancel(id).unwrap();
        assert_eq!(queue.cancel(id), invalid);
        assert_eq!(queue.resume_approved(id), invalid);
        assert_eq!(queue.state(id), Some(JobState::Cancelled));
    }
}
