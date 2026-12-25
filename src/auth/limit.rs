//! Limits login attempts, against guessing passwords.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tracing::debug;

/// Time during which attempts are counted.
const PERIOD: Duration = Duration::from_secs(5 * 60);
const MAX_PER_ADDRESS: usize = 10;
/// Also the largest number of remembered attempts.
const MAX_TOTAL: usize = 100;

/// Recent login attempts, oldest first.
#[derive(Default)]
pub struct LoginLimit(Mutex<VecDeque<(Instant, IpAddr)>>);

impl LoginLimit {
    /// Records an attempt, or returns how long to wait before the next one.
    pub fn attempt(&self, address: IpAddr) -> Result<(), Duration> {
        self.attempt_at(address, Instant::now())
    }

    fn attempt_at(&self, address: IpAddr, now: Instant) -> Result<(), Duration> {
        let address = network(address);
        let mut attempts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_old = |start: Instant| now.duration_since(start) >= PERIOD;
        while attempts.front().is_some_and(|(start, _)| is_old(*start)) {
            attempts.pop_front();
        }
        let same = || attempts.iter().filter(|(_, other)| *other == address);
        debug!(
            %address,
            for_address = same().count(),
            total = attempts.len(),
            "earlier login attempts counted"
        );
        let blocking = if same().count() >= MAX_PER_ADDRESS {
            same().next()
        } else if attempts.len() >= MAX_TOTAL {
            attempts.front()
        } else {
            None
        };
        if let Some((oldest, _)) = blocking {
            return Err(PERIOD.saturating_sub(now.duration_since(*oldest)));
        }
        attempts.push_back((now, address));
        Ok(())
    }
}

/// One subscriber usually has a whole /64 network of IPv6 addresses.
fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => {
            let bits = v6.to_bits() & !u128::from(u64::MAX);
            IpAddr::V6(Ipv6Addr::from_bits(bits))
        }
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn one_address_is_limited_and_recovers() {
        let limit = LoginLimit::default();
        let start = Instant::now();
        for _ in 0..MAX_PER_ADDRESS {
            limit.attempt_at(ip("192.0.2.1"), start).unwrap();
        }
        let later = start + Duration::from_secs(60);
        let wait = limit.attempt_at(ip("192.0.2.1"), later).unwrap_err();
        assert_eq!(wait, PERIOD - Duration::from_secs(60));
        limit.attempt_at(ip("192.0.2.2"), later).unwrap();
        limit.attempt_at(ip("192.0.2.1"), start + PERIOD).unwrap();
    }

    #[test]
    fn many_addresses_are_limited_together() {
        let limit = LoginLimit::default();
        let now = Instant::now();
        for number in 0..MAX_TOTAL {
            let address = IpAddr::from([198, 51, 100, u8::try_from(number).unwrap()]);
            limit.attempt_at(address, now).unwrap();
        }
        limit.attempt_at(ip("192.0.2.1"), now).unwrap_err();
    }

    #[test]
    fn an_ipv6_network_counts_as_one_address() {
        assert_eq!(network(ip("2001:db8::1")), network(ip("2001:db8::ffff:1")));
        assert_ne!(network(ip("2001:db8::1")), network(ip("2001:db8:0:1::1")));
        assert_eq!(network(ip("::ffff:192.0.2.1")), ip("192.0.2.1"));
    }
}
