//! Shared request accounting. Reported usage and conservative reservations
//! have separate fields; missing provider reports never become zero usage.
use crate::model::Usage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceLimits {
    pub max_tokens: Option<u64>,
    pub max_cost_usd: Option<f64>,
    /// Operator's conservative upper estimate for one request's cost.
    pub reserve_usd: f64,
    /// Conservative input size plus output allowance. Provider enforcement
    /// remains authoritative for its actual tokenization and context window.
    pub context_tokens: Option<u64>,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self { max_tokens: None, max_cost_usd: None, reserve_usd: 0.025, context_tokens: None }
    }
}

impl ResourceLimits {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.reserve_usd.is_finite()
            || self.reserve_usd <= 0.0
            || self.max_cost_usd.is_some_and(|n| !n.is_finite() || n < 0.0)
        {
            return Err("invalid monetary allocation".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceUsage {
    /// Synced request intents. Some were cancelled before dispatch.
    pub requests: u64,
    pub dispatched_requests: u64,
    pub reported_input_tokens: u64,
    pub reported_output_tokens: u64,
    pub reported_cached_tokens: u64,
    pub reported_uncached_tokens: u64,
    pub reported_cost_usd: f64,
    pub unknown_token_requests: u64,
    pub unknown_cache_requests: u64,
    pub unknown_cost_requests: u64,
    pub outstanding_requests: u64,
    pub reserved_tokens: u64,
    pub reserved_cost_usd: f64,
    pub unresolved_tokens: u64,
    pub unresolved_cost_usd: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Reservation {
    tokens: u64,
    cost: f64,
}

impl ResourceUsage {
    pub(crate) fn reserve(
        &mut self,
        limits: &ResourceLimits,
        tokens: u64,
    ) -> Result<Reservation, String> {
        if limits.context_tokens.is_some_and(|max| tokens > max) {
            return Err("configured context allowance exhausted".into());
        }
        let cost = limits.reserve_usd;
        limits.validate()?;
        let accounted = self
            .reported_input_tokens
            .saturating_add(self.reported_output_tokens)
            .saturating_add(self.reserved_tokens)
            .saturating_add(self.unresolved_tokens);
        if limits.max_tokens.is_some_and(|max| accounted.saturating_add(tokens) > max) {
            return Err("shared token allocation exhausted".into());
        }
        if limits.max_cost_usd.is_some_and(|max| {
            self.reported_cost_usd + self.reserved_cost_usd + self.unresolved_cost_usd + cost > max
        }) {
            return Err("shared monetary allocation exhausted".into());
        }
        self.requests += 1;
        self.outstanding_requests += 1;
        self.reserved_tokens += tokens;
        self.reserved_cost_usd += cost;
        Ok(Reservation { tokens, cost })
    }

    pub(crate) fn release_unissued(&mut self, reservation: Reservation) {
        self.requests -= 1;
        self.outstanding_requests -= 1;
        self.reserved_tokens -= reservation.tokens;
        self.reserved_cost_usd = (self.reserved_cost_usd - reservation.cost).max(0.0);
    }

    pub(crate) fn settle(&mut self, reservation: Reservation, usage: &Usage) {
        self.outstanding_requests -= 1;
        self.reserved_tokens -= reservation.tokens;
        self.reserved_cost_usd = (self.reserved_cost_usd - reservation.cost).max(0.0);
        self.reported_input_tokens += usage.input_tokens.unwrap_or(0);
        self.reported_output_tokens += usage.output_tokens.unwrap_or(0);
        if usage.input_tokens.is_none() || usage.output_tokens.is_none() {
            self.unknown_token_requests += 1;
            self.unresolved_tokens += reservation.tokens.saturating_sub(
                usage.input_tokens.unwrap_or(0).saturating_add(usage.output_tokens.unwrap_or(0)),
            );
        }
        match (usage.input_tokens, usage.cached_tokens) {
            (Some(input), Some(cached)) if cached <= input => {
                self.reported_cached_tokens += cached;
                self.reported_uncached_tokens += input - cached;
            }
            _ => self.unknown_cache_requests += 1,
        }
        if let Some(cost) = usage.cost_usd.filter(|n| n.is_finite() && *n >= 0.0) {
            self.reported_cost_usd += cost;
        } else {
            self.unknown_cost_requests += 1;
            self.unresolved_cost_usd += reservation.cost;
        }
    }

    pub(crate) fn record_legacy(&mut self, usage: &Usage, limits: &ResourceLimits) {
        self.requests += 1;
        self.dispatched_requests += 1;
        self.outstanding_requests += 1;
        self.reserved_cost_usd += limits.reserve_usd;
        self.settle(Reservation { tokens: 0, cost: limits.reserve_usd }, usage);
    }

    pub fn remaining_tokens(&self, limits: &ResourceLimits) -> Option<u64> {
        limits.max_tokens.map(|n| {
            n.saturating_sub(self.reported_input_tokens)
                .saturating_sub(self.reported_output_tokens)
                .saturating_sub(self.reserved_tokens)
                .saturating_sub(self.unresolved_tokens)
        })
    }

    pub fn remaining_cost(&self, limits: &ResourceLimits) -> Option<f64> {
        limits.max_cost_usd.map(|n| {
            (n - self.reported_cost_usd - self.reserved_cost_usd - self.unresolved_cost_usd)
                .max(0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier, Mutex};

    #[test]
    fn concurrent_reservations_cannot_overspend_and_unknown_cost_stays_charged() {
        let limits = ResourceLimits {
            max_cost_usd: Some(0.10),
            reserve_usd: 0.05,
            max_tokens: Some(200),
            ..Default::default()
        };
        let ledger = Arc::new(Mutex::new(ResourceUsage::default()));
        let barrier = Barrier::new(4);
        let reservations = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    let ledger = ledger.clone();
                    let limits = &limits;
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        ledger.lock().unwrap().reserve(limits, 100).ok()
                    })
                })
                .collect();
            workers.into_iter().filter_map(|w| w.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(reservations.len(), 2);
        let mut usage = ledger.lock().unwrap();
        assert_eq!(usage.outstanding_requests, 2);
        assert!(usage.reserve(&limits, 1).is_err());
        usage.settle(
            reservations[0],
            &Usage {
                input_tokens: Some(10),
                output_tokens: Some(5),
                cached_tokens: Some(4),
                cost_usd: Some(0.01),
                ..Default::default()
            },
        );
        usage.settle(reservations[1], &Usage::default());
        assert_eq!(usage.reported_input_tokens, 10);
        assert_eq!(usage.reported_cached_tokens, 4);
        assert_eq!(usage.reported_uncached_tokens, 6);
        assert_eq!(usage.outstanding_requests, 0);
        assert_eq!(usage.unresolved_tokens, 100);
        assert_eq!(usage.unknown_cost_requests, 1);
        assert!((usage.unresolved_cost_usd - 0.05).abs() < 1e-10);
        assert!(usage.reserve(&limits, 1).is_err());
        let next = ResourceLimits { max_cost_usd: Some(0.15), ..limits };
        let reservation = usage.reserve(&next, 80).unwrap();
        usage.release_unissued(reservation);
        assert_eq!(usage.outstanding_requests, 0);
        assert_eq!(usage.requests, 2);
    }
}
