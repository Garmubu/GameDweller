//! Client-side rate limiting: requests to a source are spaced by a minimum interval and
//! paused after the source reports too many requests.

use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;

#[derive(Debug)]
pub struct RateLimiter {
    min_interval: Duration,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    next_slot: Option<Instant>,
}

impl RateLimiter {
    /// Allows at most one request every `min_interval`.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            state: Mutex::new(State::default()),
        }
    }

    /// Waits until a request may be sent.
    pub async fn acquire(&self) {
        let wait_until = {
            let mut state = self.state.lock().await;
            let now = Instant::now();
            let slot = match state.next_slot {
                Some(next) if next > now => next,
                _ => now,
            };
            state.next_slot = Some(slot + self.min_interval);
            slot
        };
        tokio::time::sleep_until(wait_until).await;
    }

    /// Delays every following request by `pause` (used after an HTTP 429 answer).
    pub async fn back_off(&self, pause: Duration) {
        let mut state = self.state.lock().await;
        let until = Instant::now() + pause;
        if state.next_slot.is_none_or(|next| next < until) {
            state.next_slot = Some(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn spaces_requests() {
        let limiter = RateLimiter::new(Duration::from_millis(250));
        let start = Instant::now();
        for _ in 0..4 {
            limiter.acquire().await;
        }
        // First request immediately, then three intervals.
        assert_eq!(start.elapsed(), Duration::from_millis(750));
    }

    #[tokio::test(start_paused = true)]
    async fn back_off_delays_next_request() {
        let limiter = RateLimiter::new(Duration::from_millis(100));
        limiter.acquire().await;
        limiter.back_off(Duration::from_secs(5)).await;
        let start = Instant::now();
        limiter.acquire().await;
        assert!(start.elapsed() >= Duration::from_secs(4));
    }
}
