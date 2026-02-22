use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant};

#[derive(Debug)]
pub struct RateLimiter {
    state: Arc<Mutex<RateLimiterState>>,
}

#[derive(Debug)]
struct RateLimiterState {
    tokens: u32,
    max_tokens: u32,
    refill_rate_per_sec: f64,
    last_refill: Instant,
}

impl RateLimiter {
    pub fn new(max_requests_per_minute: u32) -> Self {
        Self {
            state: Arc::new(Mutex::new(RateLimiterState {
                tokens: max_requests_per_minute,
                max_tokens: max_requests_per_minute,
                refill_rate_per_sec: max_requests_per_minute as f64 / 60.0,
                last_refill: Instant::now(),
            })),
        }
    }

    pub async fn acquire(&self) {
        loop {
            let wait_duration = {
                let mut state = self.state.lock().await;
                state.refill();

                if state.tokens > 0 {
                    state.tokens -= 1;
                    return;
                }

                // Calculate wait time for 1 token
                Duration::from_secs_f64(1.0 / state.refill_rate_per_sec)
            };

            tokio::time::sleep(wait_duration).await;
        }
    }
}

impl RateLimiterState {
    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        let new_tokens = (elapsed * self.refill_rate_per_sec) as u32;

        if new_tokens > 0 {
            self.tokens = (self.tokens + new_tokens).min(self.max_tokens);
            self.last_refill = now;
        }
    }
}

impl Clone for RateLimiter {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rate_limiter_allows_requests() {
        let limiter = RateLimiter::new(10);
        // Should allow 10 requests immediately
        for _ in 0..10 {
            limiter.acquire().await;
        }
    }
}
